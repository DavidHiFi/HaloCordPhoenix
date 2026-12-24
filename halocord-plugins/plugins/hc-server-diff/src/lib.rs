mod logic;

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Item,
   Kind,
   Severity,
};
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::Value as Json,
   storage,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_menu_action,
      open_page,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Alerts {
   #[choice(value = "all", label = "Every change")]
   All,
   #[choice(value = "warn", label = "Changes worth a look")]
   Warn,
   #[choice(value = "danger", label = "Serious changes only")]
   Danger,
   #[choice(value = "none", label = "No pop-ups")]
   None,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "liveCheck",
      title = "Check right after a change",
      description = "Look at a watched server a few seconds after Discord says something in it \
                     changed",
      default = true
   )]
   live:      bool,
   #[setting(
      key = "delay",
      title = "Seconds to wait",
      description = "How long to wait after a change before looking, so a burst counts once, \
                     2 to 60",
      default = 5.0
   )]
   delay:     f64,
   #[setting(
      key = "startupCheck",
      title = "Check on start",
      description = "Look at every watched server when Discord starts, to catch changes made \
                     while it was closed",
      default = true
   )]
   startup:   bool,
   #[setting(
      key = "alerts",
      title = "Pop-ups",
      description = "Which changes show a pop-up; every change is kept in the list either way",
      default = Alerts::All
   )]
   alerts:    Alerts,
   #[setting(
      key = "ignorePositions",
      title = "Ignore order changes",
      description = "Leave out channels and roles moving up or down, which shifts many at once",
      default = true
   )]
   positions: bool,
   #[setting(
      key = "historySize",
      title = "Changes kept per server",
      description = "How many changes the list keeps for each server, 10 to 1000",
      default = 200.0
   )]
   size:      f64,
}

const ROOT: u32 = 0;
const QUIET: u32 = 1;
const CHECK: u32 = 2;
const WATCH: u32 = 3;
const CLEAR: u32 = 4;
const MENU: u32 = 5;
const STARTUP: u32 = 6;
const LIVE: u32 = 7;
const WATCHED: &str = "watched";
const EVENTS: [&str; 9] = [
   "GUILD_UPDATE",
   "GUILD_ROLE_CREATE",
   "GUILD_ROLE_UPDATE",
   "GUILD_ROLE_DELETE",
   "CHANNEL_CREATE",
   "CHANNEL_UPDATE",
   "CHANNEL_DELETE",
   "GUILD_EMOJIS_UPDATE",
   "GUILD_STICKERS_UPDATE",
];
const SERVER_FIELDS: [&str; 19] = [
   "icon",
   "banner",
   "splash",
   "description",
   "verification_level",
   "explicit_content_filter",
   "default_message_notifications",
   "afk_channel_id",
   "afk_timeout",
   "system_channel_id",
   "rules_channel_id",
   "public_updates_channel_id",
   "vanity_url_code",
   "owner_id",
   "mfa_level",
   "nsfw_level",
   "preferred_locale",
   "premium_tier",
   "features",
];
const CHANNEL_FIELDS: [&str; 9] = [
   "type",
   "parent_id",
   "position",
   "topic",
   "nsfw",
   "rate_limit_per_user",
   "bitrate",
   "user_limit",
   "rtc_region",
];
const ROLE_FIELDS: [&str; 7] =
   ["color", "permissions", "position", "hoist", "mentionable", "icon", "unicode_emoji"];

struct Page {
   _mounted: Mounted,
   guild:    u64,
   status:   Node,
   list:     Node,
   shown:    Vec<Node>,
}

#[derive(Default)]
struct State {
   row:     Option<Action>,
   watch:   Vec<Subscription>,
   page:    Option<Page>,
   watched: BTreeSet<u64>,
   pending: BTreeSet<u64>,
   busy:    BTreeSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn snap_key(guild: u64) -> String {
   format!("snap:{guild}")
}

fn feed_key(guild: u64) -> String {
   format!("feed:{guild}")
}

fn text(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn stack(column: bool) -> Component {
   let stack = Stack { gap: Space::Sm, align: Align::Stretch, wrap: !column };
   if column { Component::Column(stack) } else { Component::Row(stack) }
}

fn id_of(value: &Json, key: &str) -> Option<u64> {
   let value = value.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// A field as plain text: strings as they are, null as nothing, lists sorted, the rest as JSON.
fn field(value: Option<Json>) -> String {
   value.map(|value| plain(&value)).unwrap_or_default()
}

fn plain(value: &Json) -> String {
   if let Some(text) = value.text() {
      return text;
   }
   let items = value.items();
   if !items.is_empty() {
      let mut parts: Vec<String> = items.iter().map(plain).collect();
      parts.sort();
      return parts.join(", ");
   }
   match value.to_text().as_str() {
      "null" | "[]" => String::new(),
      other => other.to_owned(),
   }
}

fn item(kind: Kind, json: &Json, keys: &[&str]) -> Option<Item> {
   let id = json.get("id").and_then(|id| id.text())?;
   let name = json.get("name").and_then(|name| name.text()).unwrap_or_default();
   let fields = keys.iter().map(|key| ((*key).to_owned(), field(json.get(key)))).collect();
   Some(Item { kind, id, name, fields })
}

fn channel(json: &Json) -> Option<Item> {
   let mut item = item(Kind::Channel, json, &CHANNEL_FIELDS)?;
   let overwrites = json.get("permission_overwrites").map(|list| list.items());
   for overwrite in overwrites.unwrap_or_default() {
      let Some(id) = overwrite.get("id").and_then(|id| id.text()) else {
         continue;
      };
      let who = if field(overwrite.get("type")) == "1" { "member" } else { "role" };
      let bits = format!("{}/{}", field(overwrite.get("allow")), field(overwrite.get("deny")));
      item.fields.insert(format!("overwrite {who} {id}"), bits);
   }
   Some(item)
}

async fn read(path: String) -> Result<Json, String> {
   let response = get(path.clone()).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(match response.status {
         403 => "Discord does not let you see this server's settings".to_owned(),
         404 => "Discord does not know this server any more".to_owned(),
         status => format!("Discord answered {status}"),
      });
   }
   Json::parse(&response.body).ok_or_else(|| "Discord sent no JSON".to_owned())
}

/// A fresh picture of the server, and its name.
async fn take(guild: u64) -> Result<(String, Vec<Item>), String> {
   let server = read(format!("/guilds/{guild}")).await?;
   let channels = read(format!("/guilds/{guild}/channels")).await?;
   let title = server.get("name").and_then(|name| name.text()).unwrap_or_default();
   let mut items = Vec::new();
   let mut settings = Item {
      kind:   Kind::Server,
      id:     guild.to_string(),
      name:   title.clone(),
      fields: BTreeMap::new(),
   };
   for key in SERVER_FIELDS {
      settings.fields.insert(key.to_owned(), field(server.get(key)));
   }
   items.push(settings);
   let list = |key: &str| server.get(key).map(|list| list.items()).unwrap_or_default();
   items.extend(list("roles").iter().filter_map(|role| item(Kind::Role, role, &ROLE_FIELDS)));
   let emojis = list("emojis");
   items.extend(emojis.iter().filter_map(|emoji| item(Kind::Emoji, emoji, &["animated"])));
   let sticker_keys = ["description", "tags"];
   items.extend(list("stickers").iter().filter_map(|one| item(Kind::Sticker, one, &sticker_keys)));
   items.extend(channels.items().iter().filter_map(channel));
   Ok((title, items))
}

fn encode(title: &str, items: &[Item]) -> String {
   let rows: Vec<String> = items
      .iter()
      .map(|item| {
         let fields: Vec<String> = item
            .fields
            .iter()
            .map(|(key, value)| format!("{}:{}", logic::quote(key), logic::quote(value)))
            .collect();
         format!(
            "{{\"k\":{},\"i\":{},\"n\":{},\"f\":{{{}}}}}",
            logic::quote(item.kind.code()),
            logic::quote(&item.id),
            logic::quote(&item.name),
            fields.join(","),
         )
      })
      .collect();
   format!("{{\"t\":{},\"name\":{},\"items\":[{}]}}", now(), logic::quote(title), rows.join(","))
}

/// The last picture of the server: when it was taken, its name and its items.
fn load(guild: u64) -> Option<(u64, String, Vec<Item>)> {
   let json = storage::get(&snap_key(guild)).and_then(|text| Json::parse(&text))?;
   let taken = json.get("t").and_then(|t| t.unsigned()).unwrap_or_default();
   let title = json.get("name").and_then(|name| name.text()).unwrap_or_default();
   let items = json
      .get("items")
      .map(|items| items.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|row| {
         let kind = Kind::from_code(&row.get("k")?.text()?)?;
         let fields = row
            .get("f")
            .map(|f| f.entries())
            .unwrap_or_default()
            .into_iter()
            .map(|(key, value)| (key, value.text().unwrap_or_default()))
            .collect();
         Some(Item { kind, id: row.get("i")?.text()?, name: row.get("n")?.text()?, fields })
      })
      .collect();
   Some((taken, title, items))
}

fn feed(guild: u64) -> Vec<String> {
   storage::get(&feed_key(guild))
      .and_then(|text| Json::parse(&text))
      .map(|list| list.items().into_iter().filter_map(|line| line.text()).collect())
      .unwrap_or_default()
}

fn store_feed(guild: u64, lines: &[String]) -> Result<(), String> {
   let list: Vec<String> = lines.iter().map(|line| logic::quote(line)).collect();
   storage::set(&feed_key(guild), &format!("[{}]", list.join(",")))
      .map_err(|err| format!("could not save the change list: {}", err.name()))
}

fn load_watched() -> BTreeSet<u64> {
   storage::get(WATCHED)
      .and_then(|text| Json::parse(&text))
      .map(|list| {
         list.items().into_iter().filter_map(|id| id.text()?.parse().ok()).collect()
      })
      .unwrap_or_default()
}

fn store_watched(watched: &BTreeSet<u64>) {
   let list: Vec<String> = watched.iter().map(|id| logic::quote(&id.to_string())).collect();
   if let Err(err) = storage::set(WATCHED, &format!("[{}]", list.join(","))) {
      toast(&format!("Server Diff could not save the watched servers: {}", err.name()));
   }
}

/// Swaps overwrite ids for role names, so the list reads as people see the server.
fn readable(line: &str, items: &[Item]) -> String {
   let mut line = line.to_owned();
   for role in items.iter().filter(|item| item.kind == Kind::Role) {
      let name = role.name.trim_start_matches('@');
      let from = format!("overwrite role {}", role.id);
      line = line.replace(&from, &format!("overwrite for @{name}"));
   }
   line.replace("overwrite member ", "overwrite for member ")
}

fn severity_code(severity: Severity) -> u8 {
   match severity {
      Severity::Info => 0,
      Severity::Warn => 1,
      Severity::Danger => 2,
   }
}

fn shows_popup(alerts: Alerts, severity: Severity) -> bool {
   match alerts {
      Alerts::All => true,
      Alerts::Warn => severity >= Severity::Warn,
      Alerts::Danger => severity == Severity::Danger,
      Alerts::None => false,
   }
}

/// Looks at the server, records what changed since the last look and keeps the new picture.
async fn check(guild: u64) -> Result<String, String> {
   if !STATE.with_borrow_mut(|state| state.busy.insert(guild)) {
      return Ok("Already looking at this server".to_owned());
   }
   let taken = take(guild).await;
   STATE.with_borrow_mut(|state| state.busy.remove(&guild));
   let (title, items) = taken?;
   let options = Options::load();
   let max = options.size.clamp(10.0, 1000.0) as usize;
   let stamp = now();
   let Some((_, _, old)) = load(guild) else {
      let counts = |kind| items.iter().filter(|item| item.kind == kind).count();
      let first = format!(
         "First picture taken: {} channels, {} roles, {} emojis, {} stickers",
         counts(Kind::Channel),
         counts(Kind::Role),
         counts(Kind::Emoji),
         counts(Kind::Sticker),
      );
      storage::set(&snap_key(guild), &encode(&title, &items))
         .map_err(|err| format!("could not save the picture: {}", err.name()))?;
      store_feed(guild, &logic::push_feed(&feed(guild), &[format!("{stamp}|0|{first}")], max))?;
      return Ok(first);
   };
   let ignore: &[&str] = if options.positions { &["position"] } else { &[] };
   let changes = logic::diff(&old, &items, ignore);
   storage::set(&snap_key(guild), &encode(&title, &items))
      .map_err(|err| format!("could not save the picture: {}", err.name()))?;
   if changes.is_empty() {
      return Ok("Nothing changed since the last look".to_owned());
   }
   let lines: Vec<String> = changes
      .iter()
      .map(|change| {
         let line = readable(&readable(&change.line, &items), &old);
         format!("{stamp}|{}|{line}", severity_code(change.severity))
      })
      .collect();
   store_feed(guild, &logic::push_feed(&feed(guild), &lines, max))?;
   let worst = changes.iter().map(|change| change.severity).max().unwrap_or(Severity::Info);
   let count = changes.len();
   let plural = if count == 1 { "change" } else { "changes" };
   let note = format!("{count} {plural} in {}", if title.is_empty() { "a server" } else { &title });
   if shows_popup(options.alerts, worst) {
      toast(&format!("Server Diff: {note}"));
   }
   Ok(note)
}

fn set_status(note: &str) {
   STATE.with_borrow(|state| {
      if let Some(page) = &state.page {
         let _ = page.status.update(&text(note, TextStyle::Muted));
      }
   });
}

fn show_feed() -> Result<(), UiError> {
   let stamp = now();
   STATE.with_borrow_mut(|state| -> Result<(), UiError> {
      let Some(page) = &mut state.page else {
         return Ok(());
      };
      for old in page.shown.drain(..) {
         page.list.remove(&old);
      }
      let lines = feed(page.guild);
      if lines.is_empty() {
         let empty = "No changes recorded yet. Check now takes the first picture.";
         let node = Node::create(QUIET, &text(empty, TextStyle::Muted))?;
         page.list.insert(&node, None);
         page.shown.push(node);
      }
      for line in lines {
         let mut parts = line.splitn(3, '|');
         let when = parts.next().and_then(|when| when.parse().ok()).unwrap_or(stamp);
         let level = parts.next().unwrap_or("0");
         let body = parts.next().unwrap_or_default();
         let (prefix, style) = match level {
            "2" => ("Serious: ", TextStyle::Body),
            "1" => ("Worth a look: ", TextStyle::Body),
            _ => ("", TextStyle::Muted),
         };
         let shown = format!("{}  {prefix}{body}", logic::ago(stamp, when));
         let node = Node::create(QUIET, &text(&shown, style))?;
         page.list.insert(&node, None);
         page.shown.push(node);
      }
      Ok(())
   })
}

fn open(guild: u64) -> Result<(), UiError> {
   STATE.with_borrow_mut(|state| state.page = None);
   let watched = STATE.with_borrow(|state| state.watched.contains(&guild));
   let (title, line) = match load(guild) {
      Some((taken, title, items)) => {
         let channels = items.iter().filter(|item| item.kind == Kind::Channel).count();
         let roles = items.iter().filter(|item| item.kind == Kind::Role).count();
         let when = logic::ago(now(), taken);
         (title, format!("Last picture {when}: {channels} channels, {roles} roles"))
      },
      None => (String::new(), "No picture of this server yet".to_owned()),
   };
   let root = Node::create(ROOT, &stack(true))?;
   let heading = if title.is_empty() { "This server".to_owned() } else { title };
   root.insert(&Node::create(QUIET, &text(&heading, TextStyle::Heading))?, None);
   let status = Node::create(QUIET, &text(&line, TextStyle::Muted))?;
   root.insert(&status, None);
   let tools = Node::create(QUIET, &stack(false))?;
   tools.insert(&Node::create(CHECK, &button("Check now", ButtonStyle::Primary))?, None);
   tools.insert(&Node::create(CLEAR, &button("Clear the list", ButtonStyle::Ghost))?, None);
   root.insert(&tools, None);
   let label = "Watch this server for changes".to_owned();
   root.insert(&Node::create(WATCH, &Component::Toggle(Toggle { label, on: watched }))?, None);
   let scroll = Component::Scroll(Scroll { max_height: Some(520), columns: 1 });
   let list = Node::create(QUIET, &scroll)?;
   root.insert(&list, None);
   let mounted = open_page("Server Diff", &root)?;
   STATE.with_borrow_mut(|state| {
      let shown = Vec::new();
      state.page = Some(Page { _mounted: mounted, guild, status, list, shown });
   });
   show_feed()
}

fn page_guild() -> Option<u64> {
   STATE.with_borrow(|state| state.page.as_ref().map(|page| page.guild))
}

async fn check_and_show(guild: u64) {
   let note = check(guild).await.unwrap_or_else(|err| format!("Could not look: {err}"));
   if page_guild() == Some(guild) {
      set_status(&note);
      if let Err(err) = show_feed() {
         toast(&format!("Server Diff could not show the list: {}", err.name()));
      }
   }
}

fn set_watched(guild: u64, on: bool) {
   let watched = STATE.with_borrow_mut(|state| {
      if on {
         state.watched.insert(guild);
      } else {
         state.watched.remove(&guild);
      }
      state.watched.clone()
   });
   store_watched(&watched);
}

fn add_row() -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
   let row = MenuAction {
      row:         Choice { label: "Server changes".to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let action = add_menu_action(MENU, MenuTarget::Guild, &row)
      .map_err(|err| format!("menu row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

struct ServerDiff;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, gateway],
   description: "Keeps a picture of the servers you choose and lists what changed in their \
                 channels, roles, emojis and settings",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ServerDiff {
   async fn init() -> Result<(), String> {
      add_row()?;
      let watch = EVENTS
         .iter()
         .filter_map(|event| {
            subscribe(LIVE, event, Filter { channel: None, guild: None, author: None }).ok()
         })
         .collect();
      let watched = load_watched();
      let start = Options::load().startup && !watched.is_empty();
      STATE.with_borrow_mut(|state| {
         state.watch = watch;
         state.watched = watched;
      });
      if start {
         defer(STARTUP, 0);
      }
      Ok(())
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag != STARTUP {
         return;
      }
      let guilds: Vec<u64> = STATE.with_borrow(|state| state.watched.iter().copied().collect());
      for guild in guilds {
         check_and_show(guild).await;
         sleep(1500).await;
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(guild) = id_of(&json, "guild_id").or_else(|| id_of(&json, "id")) else {
         return;
      };
      let options = Options::load();
      if !options.live {
         return;
      }
      let fresh = STATE.with_borrow_mut(|state| {
         state.watched.contains(&guild) && state.pending.insert(guild)
      });
      if !fresh {
         return;
      }
      sleep((options.delay.clamp(2.0, 60.0) * 1000.0) as u32).await;
      STATE.with_borrow_mut(|state| state.pending.remove(&guild));
      check_and_show(guild).await;
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if let Err(err) = open(id) {
         toast(&format!("Server Diff could not open: {}", err.name()));
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      let Some(guild) = page_guild() else {
         return;
      };
      match (tag, event) {
         (ROOT, Event::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (CHECK, Event::Press) => {
            set_status("Looking");
            check_and_show(guild).await;
         },
         (WATCH, Event::Toggled(on)) => {
            set_watched(guild, on);
            set_status(if on { "Watching this server" } else { "No longer watching" });
         },
         (CLEAR, Event::Press) => {
            storage::delete(&feed_key(guild));
            set_status("List cleared; the last picture is kept");
            if let Err(err) = show_feed() {
               toast(&format!("Server Diff could not show the list: {}", err.name()));
            }
         },
         _ => {},
      }
   }
}
