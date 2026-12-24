//! I Remember You: keeps a list of the people you talk with, per server, in case you lose access.
//!
//! Equicord's version saved server owners, the members of servers you own and everyone you
//! replied to or mentioned. This does the same from the client's cache and your own sent
//! messages, adds the people in your DMs, and shows the list on a page from `/remembered`.

mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use hcs_logic::links;
use logic::{
   Group,
   Person,
};
use sunbird::plugin::{
   commands::{
      Command,
      CommandShape,
      Invocation,
      Outcome,
      declare_command,
   },
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   storage,
   types::Place,
   ui::{
      ButtonStyle,
      Component,
      Mounted,
      Node,
      Scroll,
      Space,
      TextStyle,
      UiError,
      copy,
      open_page,
      open_url,
      toast,
   },
};
use window::{
   Area,
   Made,
   QUIET,
   button,
   column,
   divider,
   image,
   input,
   row,
   text,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "commandName",
      title = "Command name",
      description = "What you type after the slash to open the list",
      default = "remembered"
   )]
   name:     String,
   #[setting(
      key = "owners",
      title = "Server owners",
      description = "Save the owner of every server you are in",
      default = true
   )]
   owners:   bool,
   #[setting(
      key = "ownedMembers",
      title = "Members of your servers",
      description = "Save the members of servers you own",
      default = true
   )]
   members:  bool,
   #[setting(
      key = "memberLimit",
      title = "Members saved per server",
      description = "At most this many members from each server you own",
      default = 1000.0
   )]
   limit:    f64,
   #[setting(
      key = "dms",
      title = "People in your DMs",
      description = "Save everyone in your direct and group messages",
      default = true
   )]
   dms:      bool,
   #[setting(
      key = "messages",
      title = "Replies and mentions",
      description = "Save people you reply to or mention in your messages",
      default = true
   )]
   messages: bool,
   #[setting(
      key = "shown",
      title = "Rows per place",
      description = "How many people the page shows for each server. Copy all has everyone",
      default = 50.0
   )]
   shown:    f64,
}

const COMMAND: u32 = 1;
const PAGE: u32 = 2;
const COPY_ALL: u32 = 4;
const REFRESH: u32 = 5;
const READY: u32 = 6;
const MESSAGE: u32 = 7;
const FILTER: u32 = 8;
/// The buttons of the saved list, one tag for each of `Page::list` from here.
const LIST: u32 = 1000;
/// The buttons under the filter box, one tag for each of `Page::found` from here.
const FOUND: u32 = 1_000_000;

/// Every server with its name, its owner's id, and the owner's names when cached.
const OWNERS: &str = "SELECT ltrim(g.k, '0'), json_extract(CAST(g.v AS TEXT), '$.properties.name'),
   json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'),
   json_extract(CAST(u.v AS TEXT), '$.global_name'), json_extract(CAST(u.v AS TEXT), '$.username'),
   json_extract(CAST(u.v AS TEXT), '$.avatar')
   FROM guilds g LEFT JOIN users u
   ON u.k = printf('%020d', json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'))";

/// Up to ?2 loaded members of server ?1. Member keys are `guild:user`, zero-padded to 20 digits.
const MEMBERS: &str = "SELECT ltrim(substr(m.k, 22), '0'),
   json_extract(CAST(u.v AS TEXT), '$.global_name'), json_extract(CAST(u.v AS TEXT), '$.username'),
   json_extract(CAST(u.v AS TEXT), '$.bot'),
   json_extract(CAST(u.v AS TEXT), '$.avatar')
   FROM members m LEFT JOIN users u ON u.k = substr(m.k, 22)
   WHERE m.k >= printf('%020d:', ?1) AND m.k < printf('%020d;', ?1) LIMIT CAST(?2 AS INTEGER)";

/// Everyone in your direct and group messages, which sit under server 0.
const DMS: &str = "SELECT r.value, json_extract(CAST(u.v AS TEXT), '$.global_name'),
   json_extract(CAST(u.v AS TEXT), '$.username'), json_extract(CAST(u.v AS TEXT), '$.bot'),
   json_extract(CAST(u.v AS TEXT), '$.avatar')
   FROM channels c, json_each(CAST(c.v AS TEXT), '$.recipient_ids') r
   LEFT JOIN users u ON u.k = printf('%020d', r.value)
   WHERE c.k >= '00000000000000000000:' AND c.k < '00000000000000000000;'
   AND json_extract(CAST(c.v AS TEXT), '$.type') IN (1, 3)";

const GUILD_NAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.properties.name')
   FROM guilds WHERE k = printf('%020d', ?1)";

const DMS_NAME: &str = "Direct messages";

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   command: Option<Command>,
   page:    Option<Page>,
}

/// What a button in the page does.
#[derive(Clone, Copy)]
enum Act {
   CopyServer(u64),
   CopyUser(u64),
   Profile(u64),
}

struct Page {
   _mounted: Mounted,
   groups:   Vec<Group>,
   results:  Area,
   list:     Vec<Act>,
   found:    Vec<Act>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

fn cell_id(cell: Option<&Cell>) -> Option<u64> {
   cell_text(cell)?.trim().parse().ok().filter(|id| *id > 0)
}

fn is_bot(cell: Option<&Cell>) -> bool {
   matches!(cell, Some(Cell::Integer(n)) if *n != 0)
}

/// Reads group `id` from storage, or an empty one named `name`.
fn load(id: u64, name: &str) -> Group {
   let mut group = Group {
      id,
      name: name.to_owned(),
      people: Vec::new(),
   };
   let Some(json) = storage::get(&logic::key(id)).and_then(|text| Value::parse(&text)) else {
      return group;
   };
   if group.name.is_empty() {
      group.name = json.get("name").and_then(|v| v.text()).unwrap_or_default();
   }
   for row in json.get("people").map(|v| v.items()).unwrap_or_default() {
      let items = row.items();
      let Some(id) = items.first().and_then(Value::unsigned) else { continue };
      group.people.push(Person {
         id,
         name: items.get(1).and_then(Value::text).unwrap_or_default(),
         owner: items.get(2).and_then(Value::unsigned).unwrap_or(0) != 0,
         seen: items.get(3).and_then(Value::unsigned).unwrap_or(0),
         username: items.get(4).and_then(Value::text).unwrap_or_default(),
         avatar: items.get(5).and_then(Value::text).unwrap_or_default(),
      });
   }
   group
}

fn save(group: &Group) {
   if let Err(err) = storage::set(&group.key(), &group.to_json()) {
      sunbird::plugin::log::write(
         sunbird::plugin::log::Level::Warn,
         &format!("could not save {}: {err:?}", group.name),
      );
   }
}

/// Merges `people` into group `id` and saves it.
fn remember(id: u64, name: &str, people: Vec<Person>) {
   if people.is_empty() {
      return;
   }
   let mut group = load(id, name);
   for person in people {
      group.merge(person);
   }
   save(&group);
}

/// Saves server owners, members of your own servers and the people in your DMs from the cache.
async fn scan() -> Result<usize, String> {
   let options = Options::load();
   let me = current_user();
   let time = now();
   let mut saved = 0;
   let person = |id: u64, global: Option<&Cell>, user: Option<&Cell>, avatar: Option<&Cell>| {
      let user = cell_text(user);
      Person {
         id,
         name: logic::label(cell_text(global).as_deref(), user.as_deref(), id),
         owner: false,
         seen: time,
         username: user.unwrap_or_default(),
         avatar: cell_text(avatar).unwrap_or_default(),
      }
   };
   let servers = sql(OWNERS.to_owned(), Vec::new()).await?.rows;
   for row in &servers {
      let Some(guild) = cell_id(row.first()) else { continue };
      let name = cell_text(row.get(1)).unwrap_or_else(|| guild.to_string());
      let owner = cell_id(row.get(2));
      let mut people = Vec::new();
      if options.owners
         && let Some(owner) = owner
      {
         people.push(Person { owner: true, ..person(owner, row.get(3), row.get(4), row.get(5)) });
      }
      if options.members && owner.is_some() && owner == me {
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
         let limit = options.limit.clamp(1.0, 10_000.0) as u64;
         let rows = sql(MEMBERS.to_owned(), vec![guild.to_string(), limit.to_string()]).await?.rows;
         for member in &rows {
            let Some(id) = cell_id(member.first()) else { continue };
            if !is_bot(member.get(3)) && Some(id) != me {
               people.push(person(id, member.get(1), member.get(2), member.get(4)));
            }
         }
      }
      saved += people.len();
      remember(guild, &name, people);
   }
   if options.dms {
      let rows = sql(DMS.to_owned(), Vec::new()).await?.rows;
      let people: Vec<Person> = rows
         .iter()
         .filter(|row| !is_bot(row.get(3)))
         .filter_map(|row| {
            let id = cell_id(row.first())?;
            (Some(id) != me).then(|| person(id, row.get(1), row.get(2), row.get(4)))
         })
         .collect();
      saved += people.len();
      remember(0, DMS_NAME, people);
   }
   Ok(saved)
}

/// Saves who you replied to or mentioned in a message you sent.
async fn sent(json: &Value) {
   let Some(me) = current_user() else { return };
   let author = json.get("author").and_then(|a| a.get("id")).and_then(|id| id.unsigned());
   if author != Some(me) || !Options::load().messages {
      return;
   }
   let time = now();
   let mut users = json.get("mentions").map(|list| list.items()).unwrap_or_default();
   if let Some(replied) = json.get("referenced_message").and_then(|m| m.get("author")) {
      users.push(replied);
   }
   let people: Vec<Person> = users
      .iter()
      .filter(|user| !user.get("bot").and_then(|b| b.boolean()).unwrap_or(false))
      .filter_map(|user| {
         let id = user.get("id")?.unsigned().filter(|id| *id != me)?;
         let global = user.get("global_name").and_then(|v| v.text());
         let name = user.get("username").and_then(|v| v.text());
         Some(Person {
            id,
            name: logic::label(global.as_deref(), name.as_deref(), id),
            owner: false,
            seen: time,
            username: name.unwrap_or_default(),
            avatar: user.get("avatar").and_then(|v| v.text()).unwrap_or_default(),
         })
      })
      .collect();
   if people.is_empty() {
      return;
   }
   match json.get("guild_id").and_then(|id| id.unsigned()) {
      Some(guild) => {
         let name = sql(GUILD_NAME.to_owned(), vec![guild.to_string()])
            .await
            .ok()
            .and_then(|rows| cell_text(rows.rows.first()?.first()))
            .unwrap_or_default();
         remember(guild, &name, people);
      },
      None => remember(0, DMS_NAME, people),
   }
}

fn saved_groups() -> Vec<Group> {
   let mut groups: Vec<Group> = storage::keys()
      .iter()
      .filter_map(|key| logic::group_id(key))
      .map(|id| load(id, ""))
      .filter(|group| !group.people.is_empty())
      .collect();
   logic::sort(&mut groups);
   groups
}

/// Keeps what a button does and gives the button its tag.
fn act(acts: &mut Vec<Act>, first: u32, act: Act, label: &str) -> Made {
   let tag = first + u32::try_from(acts.len()).unwrap_or(0);
   acts.push(act);
   button(tag, label, ButtonStyle::Secondary)
}

/// One person: picture, tag, when they were last updated, and what can be done with them.
fn person_row(person: &Person, mark_owner: bool, acts: &mut Vec<Act>, first: u32) -> Made {
   let owner = if mark_owner && person.owner { " (owner)" } else { "" };
   let picture = links::avatar(person.id, Some(&person.avatar), 64);
   row(Space::Sm, vec![
      image(&picture, 24, 24)?,
      text(&format!("{}{owner}", person.tag()), TextStyle::Body)?,
      text(&person.details(), TextStyle::Muted)?,
      act(acts, first, Act::Profile(person.id), "View Profile")?,
      act(acts, first, Act::CopyUser(person.id), "Copy User ID")?,
   ])
}

/// The people under the filter box, or nothing while it is empty.
fn results(people: &[Person], typed: &str, shown: usize, acts: &mut Vec<Act>) -> Made {
   let mut rows = Vec::new();
   for person in people.iter().take(shown) {
      rows.push(person_row(person, false, acts, FOUND)?);
   }
   if !typed.trim().is_empty() {
      if people.is_empty() {
         rows.push(text("Nobody saved has that in their name", TextStyle::Muted)?);
      } else if people.len() > shown {
         let more = format!("And {} more. Type more of the name.", people.len() - shown);
         rows.push(text(&more, TextStyle::Muted)?);
      }
      rows.push(divider()?);
   }
   column(Space::Sm, rows)
}

/// A server's heading and its people.
fn group_section(group: &Group, shown: usize, acts: &mut Vec<Act>) -> Made {
   let count = group.people.len();
   let title = if count > shown {
      format!("{} ({count}, first {shown} shown)", group.name)
   } else {
      format!("{} ({count})", group.name)
   };
   let mut heading = vec![text(&title, TextStyle::Heading)?];
   if group.id != 0 {
      heading.push(act(acts, LIST, Act::CopyServer(group.id), "Copy Server ID")?);
   }
   let mut rows = vec![row(Space::Sm, heading)?];
   for person in group.people.iter().take(shown) {
      rows.push(person_row(person, true, acts, LIST)?);
   }
   column(Space::Sm, rows)
}

/// How many people are drawn for each place.
fn shown() -> usize {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let shown = Options::load().shown.clamp(1.0, 500.0) as usize;
   shown
}

/// Opens the page with everyone saved.
fn show() -> Result<(), UiError> {
   let shown = shown();
   let groups = saved_groups();
   let mut list = Vec::new();
   let results = Area::new(column(Space::None, Vec::new())?)?;
   let about = "Provides a list of users you have mentioned or replied to, or those who own the \
                servers you belong to (owner), or are members of your guild. Saved on this \
                computer only.";
   let root = window::tagged_column(PAGE, Space::Md, vec![
      text(about, TextStyle::Muted)?,
      row(Space::Sm, vec![
         button(COPY_ALL, "Copy all", ButtonStyle::Secondary)?,
         button(REFRESH, "Save from cache now", ButtonStyle::Secondary)?,
         text(&logic::heading(&groups), TextStyle::Muted)?,
      ])?,
      input(FILTER, "", "Filter by tag, username", false)?,
   ])?;
   root.insert(results.node(), None);
   let body = Node::create(QUIET, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   for group in &groups {
      body.insert(&group_section(group, shown, &mut list)?, None);
   }
   root.insert(&body, None);
   let mounted = open_page("I Remember You", &root)?;
   let page = Page { _mounted: mounted, groups, results, list, found: Vec::new() };
   STATE.with_borrow_mut(|state| state.page = Some(page));
   Ok(())
}

/// Draws who the filter finds, leaving the list below where it was.
fn filter(typed: &str) {
   let shown = shown();
   STATE.with_borrow_mut(|state| {
      let Some(page) = &mut state.page else { return };
      let mut acts = Vec::new();
      let people = logic::found(&page.groups, typed);
      if let Ok(body) = results(&people, typed, shown, &mut acts) {
         page.results.swap(body);
         page.found = acts;
      }
   });
}

fn run(act: Act) {
   match act {
      Act::CopyServer(id) => {
         copy(&id.to_string());
         toast("Server ID copied to clipboard");
      },
      Act::CopyUser(id) => {
         copy(&id.to_string());
         toast("User ID copied to clipboard");
      },
      Act::Profile(id) => {
         if open_url(&links::profile(id)).is_err() {
            toast("Could not open that profile");
         }
      },
   }
}

fn declare() -> Result<(), String> {
   let name = logic::command_name(&Options::load().name).unwrap_or_else(|| "remembered".to_owned());
   STATE.with_borrow_mut(|state| state.command = None);
   let command = declare_command(
      COMMAND,
      &name,
      "Shows everyone I Remember You has saved",
      None,
      &CommandShape::Options(Vec::new()),
   )
   .map_err(|err| format!("/{name}: {err:?}"))?;
   STATE.with_borrow_mut(|state| state.command = Some(command));
   Ok(())
}

struct IRememberYou;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Keeps a list of the people you talk with, per server, in case you lose access",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for IRememberYou {
   async fn init() -> Result<(), String> {
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(READY, "READY", all()).map_err(gateway)?,
         subscribe(MESSAGE, "MESSAGE_CREATE", all()).map_err(gateway)?,
      ];
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      declare()?;
      if current_user().is_some() {
         let _ = scan().await;
      }
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Name)
         && let Err(err) = declare()
      {
         toast(&format!("I Remember You: {err}"));
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         READY => {
            let _ = scan().await;
         },
         MESSAGE => sent(&payload.json()).await,
         _ => {},
      }
   }

   async fn invoked(_tag: u32, _invocation: Invocation, _place: Place) -> Outcome {
      match show() {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not open the list: {err:?}")),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == PAGE && matches!(event, Event::Dismissed) {
         STATE.with_borrow_mut(|state| state.page = None);
         return;
      }
      if let (FILTER, Event::Input(typed)) = (tag, &event) {
         filter(typed);
         return;
      }
      if !matches!(event, Event::Press) {
         return;
      }
      match tag {
         COPY_ALL => {
            copy(&logic::export(&saved_groups()));
            toast("Copied everyone saved");
         },
         REFRESH => match scan().await {
            Ok(count) => {
               toast(&format!("Saved {count} entries from the cache"));
               if let Err(err) = show() {
                  toast(&format!("Could not reopen the list: {err:?}"));
               }
            },
            Err(err) => toast(&format!("Could not read the cache: {err}")),
         },
         tag if tag >= LIST => {
            let act = STATE.with_borrow(|state| {
               let page = state.page.as_ref()?;
               match tag.checked_sub(FOUND) {
                  Some(index) => page.found.get(index as usize).copied(),
                  None => page.list.get((tag - LIST) as usize).copied(),
               }
            });
            if let Some(act) = act {
               run(act);
            }
         },
         _ => {},
      }
   }
}
