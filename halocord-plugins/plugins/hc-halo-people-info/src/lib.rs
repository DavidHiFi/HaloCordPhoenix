//! People info: Halo's LastActive and ModView. "Find their last message" in a person's menu
//! searches the open server or chat for what they wrote last and offers to open it, and "Mod
//! View" opens a page of what a server knows about a member: when they made their account and
//! joined, their roles, a running timeout, their member flags and how many messages they have
//! there. Both only read: nothing is changed on Discord.
mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   discord::get,
   host::{
      local_offset,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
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
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      choose,
      copy,
      current_place,
      open_page,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "lastActive",
      title = "Last active",
      description = "\"Find their last message\" in a person's menu finds what they wrote last in the open server or chat. Last Active (hc-last-active) does this too",
      default = false
   )]
   last_active: bool,
   #[setting(
      key = "modView",
      title = "Mod View",
      description = "\"Mod View\" in a person's menu, in a server, shows their account age, join date, roles, timeout and member flags",
      default = true
   )]
   mod_view:    bool,
   #[setting(
      key = "countMessages",
      title = "Count their messages",
      description = "Mod View also says how many messages they have in the server (one search)",
      default = true
   )]
   count:       bool,
}

const LAST_ROW: u32 = 1;
const MOD_ROW: u32 = 2;
const STATIC: u32 = 10;
const COPY_ID: u32 = 11;
const FIND_LAST: u32 = 12;

#[derive(Default)]
struct State {
   rows: Vec<Action>,
   page: Option<Mounted>,
   /// The person and server the open Mod View is about.
   shown: Option<(u64, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn key(id: u64) -> String {
   format!("{id:020}")
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn when(at: u64) -> String {
   logic::when(at, now(), local_offset(at).unwrap_or(0))
}

/// A person's name as Discord shows it, from the cache, else their id.
async fn user_name(user: u64) -> String {
   let query = "SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
                json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k = ?";
   let rows = sql(query.to_owned(), vec![key(user)]).await.map(|rows| rows.rows).unwrap_or_default();
   cell_text(rows.first().and_then(|row| row.first())).unwrap_or_else(|| user.to_string())
}

/// A channel's name from the cache, as `#name`, or "a chat" for an unnamed DM.
async fn channel_name(channel: u64) -> String {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE k LIKE ?".to_owned(),
      vec![format!("%:{}", key(channel))],
   )
   .await
   .map(|rows| rows.rows)
   .unwrap_or_default();
   match cell_text(rows.first().and_then(|row| row.first())) {
      Some(name) if !name.is_empty() => format!("#{name}"),
      _ => "your chat".to_owned(),
   }
}

struct Found {
   total:   u64,
   message: Option<(u64, u64, String, u64)>,
}

/// The newest message by `user` in the open place, and how many they have there.
async fn search(place: &Place, user: u64) -> Result<Found, String> {
   let path = logic::search_path(place.guild, place.channel, user).ok_or("open a server or a chat first")?;
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if response.status == 202 {
      return Err("Discord is still indexing these messages, try again in a few seconds".to_owned());
   }
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let json = Value::parse(&response.body).ok_or("Discord's answer wasn't JSON")?;
   let total = json.get("total_results").and_then(|total| total.unsigned()).unwrap_or(0);
   let first = json
      .get("messages")
      .and_then(|groups| groups.items().into_iter().next())
      .and_then(|group| group.items().into_iter().next());
   let message = first.and_then(|message| {
      let id = message.get("id").as_ref().and_then(snowflake)?;
      let channel = message.get("channel_id").as_ref().and_then(snowflake)?;
      let mut text = message.get("content").and_then(|content| content.text()).unwrap_or_default();
      let files = message.get("attachments").map(|list| list.items().len()).unwrap_or(0);
      if text.trim().is_empty() {
         text = if files > 0 { format!("({files} file{})", if files == 1 { "" } else { "s" }) } else { "(no text)".to_owned() };
      }
      let at = message
         .get("timestamp")
         .and_then(|at| at.text())
         .and_then(|at| logic::iso_ms(&at))
         .unwrap_or_else(|| logic::created_at(id));
      Some((id, channel, text, at))
   });
   Ok(Found { total, message })
}

async fn last_active(user: u64) {
   let place = place_with_guild().await;
   let name = user_name(user).await;
   let found = match search(&place, user).await {
      Ok(found) => found,
      Err(err) => {
         toast(&format!("Could not search: {err}"));
         return;
      },
   };
   let Some((id, channel, text, at)) = found.message else {
      let _ = choose(
         Some(format!("{name}'s last message")),
         Some("No messages from them here.".to_owned()),
         vec![Choice { label: "Close".to_owned(), icon: None, danger: false }],
      )
      .await;
      return;
   };
   let place_name = channel_name(channel).await;
   let body = format!(
      "{}, in {place_name}:\n{}\n\n{} message{} from them here in all.",
      when(at),
      logic::preview(&text, 300),
      logic::count(found.total),
      if found.total == 1 { "" } else { "s" }
   );
   let link = logic::message_link(place.guild, channel, id);
   let options = vec![
      Choice { label: "Open it".to_owned(), icon: None, danger: false },
      Choice { label: "Copy link".to_owned(), icon: None, danger: false },
      Choice { label: "Close".to_owned(), icon: None, danger: false },
   ];
   match choose(Some(format!("{name}'s last message")), Some(body), options).await {
      Some(0) => {
         if let Err(err) = open_url(&link) {
            copy(&link);
            toast(&format!("Could not open it ({}), so the link is copied", err.name()));
         }
      },
      Some(1) => {
         copy(&link);
         toast("Copied the message's link");
      },
      _ => {},
   }
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| format!("{err:?}"))
}

fn label(value: String, style: TextStyle) -> Result<Node, String> {
   node(STATIC, &Component::Text(Text { value, style, color: None }))
}

fn button(tag: u32, text: &str) -> Result<Node, String> {
   node(tag, &Component::Button(Button {
      label:    text.to_owned(),
      icon:     None,
      style:    ButtonStyle::Secondary,
      active:   false,
      disabled: false,
   }))
}

/// The member as Discord has them now, else as the cache last saw them, else none.
async fn member(guild: u64, user: u64) -> Result<Option<Value>, String> {
   match get(format!("/guilds/{guild}/members/{user}")).await {
      Ok(response) if response.status == 200 => return Ok(Value::parse(&response.body)),
      Ok(response) if response.status == 404 => return Ok(None),
      Ok(response) => write(Level::Warn, &format!("hc-halo-people-info: member read answered {}", response.status)),
      Err(err) => write(Level::Warn, &format!("hc-halo-people-info: member read: {}", err.name())),
   }
   let rows = sql("SELECT CAST(v AS TEXT) FROM members WHERE k = ?".to_owned(), vec![format!("{}:{}", key(guild), key(user))])
      .await?
      .rows;
   Ok(cell_text(rows.first().and_then(|row| row.first())).and_then(|text| Value::parse(&text)))
}

/// Each role's name and position on server `guild`, from the cache.
async fn role_names(guild: u64) -> Vec<(u64, String, i64)> {
   let rows = sql("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?".to_owned(), vec![key(guild)])
      .await
      .map(|rows| rows.rows)
      .unwrap_or_default();
   let Some(json) = cell_text(rows.first().and_then(|row| row.first())).and_then(|text| Value::parse(&text)) else {
      return Vec::new();
   };
   json.get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|role| {
         Some((
            role.get("id").as_ref().and_then(snowflake)?,
            role.get("name").and_then(|name| name.text()).unwrap_or_default(),
            role.get("position").and_then(|position| position.integer()).unwrap_or(0),
         ))
      })
      .collect()
}

async fn mod_view(user: u64) -> Result<(), String> {
   let place = place_with_guild().await;
   let guild = place.guild.ok_or("open a server first")?;
   let name = user_name(user).await;
   let Some(member) = member(guild, user).await? else {
      return Err(format!("{name} isn't in this server"));
   };
   let at = now();
   let mut lines = vec![format!("User ID: {user}"), format!("Account created: {}", when(logic::created_at(user)))];
   if let Some(nick) = member.get("nick").and_then(|nick| nick.text()).filter(|nick| !nick.is_empty()) {
      lines.push(format!("Server nickname: {nick}"));
   }
   if let Some(joined) = member.get("joined_at").and_then(|joined| joined.text()).and_then(|joined| logic::iso_ms(&joined)) {
      lines.push(format!("Joined this server: {}", when(joined)));
   }
   if let Some(boost) = member.get("premium_since").and_then(|since| since.text()).and_then(|since| logic::iso_ms(&since)) {
      lines.push(format!("Boosting since: {}", when(boost)));
   }
   let timeout = member
      .get("communication_disabled_until")
      .and_then(|until| until.text())
      .and_then(|until| logic::iso_ms(&until))
      .filter(|until| *until > at);
   lines.push(match timeout {
      Some(until) => format!("Timed out until: {}", when(until)),
      None => "Timed out: no".to_owned(),
   });
   if let Some(until) = member
      .get("unusual_dm_activity_until")
      .and_then(|until| until.text())
      .and_then(|until| logic::iso_ms(&until))
      .filter(|until| *until > at)
   {
      lines.push(format!("Unusual DM activity flagged until: {}", when(until)));
   }
   if member.get("pending").and_then(|pending| pending.boolean()) == Some(true) {
      lines.push("Hasn't passed the server's rules screen yet".to_owned());
   }
   let flags = logic::member_flags(member.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0));
   lines.push(format!("Member flags: {}", if flags.is_empty() { "none".to_owned() } else { flags.join(", ") }));
   let held: Vec<u64> = member.get("roles").map(|list| list.items()).unwrap_or_default().iter().filter_map(snowflake).collect();
   let mut roles: Vec<(u64, String, i64)> =
      role_names(guild).await.into_iter().filter(|(id, ..)| held.contains(id)).collect();
   roles.sort_by_key(|role| std::cmp::Reverse(role.2));
   let role_line = if roles.is_empty() {
      "none".to_owned()
   } else {
      roles.iter().map(|(_, name, _)| name.as_str()).collect::<Vec<_>>().join(", ")
   };
   lines.push(format!("Roles ({}): {role_line}", roles.len()));
   if Options::load().count {
      let here = Place { guild: Some(guild), channel: None };
      lines.push(match search(&here, user).await {
         Ok(found) => {
            let last = found.message.map(|(.., at)| format!(", the last {}", when(at))).unwrap_or_default();
            format!("Messages here: {}{last}", logic::count(found.total))
         },
         Err(err) => format!("Messages here: unknown ({err})"),
      });
   }

   let root = node(STATIC, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
   root.insert(&label(name.clone(), TextStyle::Heading)?, None);
   for line in lines {
      root.insert(&label(line, TextStyle::Body)?, None);
   }
   let buttons = node(STATIC, &Component::Row(Stack { gap: Space::Sm, align: Align::Center, wrap: true }))?;
   buttons.insert(&button(COPY_ID, "Copy ID")?, None);
   buttons.insert(&button(FIND_LAST, "Find their last message")?, None);
   root.insert(&buttons, None);
   let page = open_page(&format!("Mod View: {name}"), &root).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(page);
      state.shown = Some((user, guild));
   });
   Ok(())
}

fn add_rows() -> Result<(), String> {
   let row = |label: &str| MenuAction {
      row:         Choice { label: label.to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let last = add_menu_action(LAST_ROW, MenuTarget::User, &row("Find their last message"))
      .map_err(|err| format!("last active row: {}", err.name()))?;
   let mod_view =
      add_menu_action(MOD_ROW, MenuTarget::User, &row("Mod View")).map_err(|err| format!("mod view row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.rows = vec![last, mod_view]);
   Ok(())
}


thread_local! {
   /// The last channel whose server was looked up, and that server.
   static GUILD_OF: std::cell::Cell<Option<(u64, Option<u64>)>> = const { std::cell::Cell::new(None) };
}

/// The server `channel` belongs to, from the key Phoenix's cache files the channel under, looked
/// up once per channel.
async fn guild_of(channel: u64) -> Option<u64> {
   if let Some((_, guild)) = GUILD_OF.get().filter(|(known, _)| *known == channel) {
      return guild;
   }
   let rows = sql("SELECT k FROM channels WHERE k LIKE ? LIMIT 1".to_owned(), vec![logic::channel_pattern(channel)]).await.ok()?.rows;
   let guild = match rows.first().and_then(|row| row.first()) {
      Some(Cell::Text(key)) => logic::guild_in_key(key),
      _ => None,
   };
   GUILD_OF.set(Some((channel, guild)));
   guild
}

/// The open place with its server: Sunbird's desktop place names only the channel.
async fn place_with_guild() -> sunbird::plugin::types::Place {
   let mut place = current_place();
   if place.guild.is_none()
      && let Some(channel) = place.channel
   {
      place.guild = guild_of(channel).await;
   }
   place
}

struct PeopleInfo;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   enabled: false,
   description: "Last active and Mod View: find someone's last message, and a page of what a server knows about a member",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for PeopleInfo {
   async fn init() -> Result<(), String> {
      add_rows()
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, _id: u64) -> bool {
      let options = Options::load();
      let place = current_place();
      match tag {
         LAST_ROW => options.last_active && (place.guild.is_some() || place.channel.is_some()),
         // The server is looked up when pressed; hidden only where the cache said a DM.
         MOD_ROW => {
            options.mod_view
               && (place.guild.is_some()
                  || place.channel.is_some_and(|channel| GUILD_OF.get().is_none_or(|(known, guild)| known != channel || guild.is_some())))
         },
         _ => false,
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match tag {
         LAST_ROW => last_active(id).await,
         MOD_ROW => {
            if let Err(err) = mod_view(id).await {
               toast(&format!("Mod View: {err}"));
            }
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match event {
         UiEvent::Press => {
            let Some((user, _guild)) = STATE.with_borrow(|state| state.shown) else { return };
            match tag {
               COPY_ID => {
                  copy(&user.to_string());
                  toast("Copied their user ID");
               },
               FIND_LAST => last_active(user).await,
               _ => {},
            }
         },
         UiEvent::Dismissed => STATE.with_borrow_mut(|state| {
            state.page = None;
            state.shown = None;
         }),
         _ => {},
      }
   }
}
