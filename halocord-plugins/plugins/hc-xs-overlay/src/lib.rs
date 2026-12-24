//! XSOverlay: forwards Discord notifications to XSOverlay, for VR.
//!
//! Ported from Equicord's XSOverlay. Messages and incoming calls that earn
//! a notification are formatted the original's way (coloured mentions,
//! lengths by content) and sent over a websocket to XSOverlay on this
//! computer, reconnecting when it comes and goes. The original's UDP
//! fallback needs a native helper program this port does not carry, so the
//! `preferUDP` setting is left out. Which guild messages ping you is
//! mirrored from the message itself (mentions of you, everyone, or a role
//! you hold); per-channel Discord notification settings are not consulted.

mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Place;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   http::{
      Method as HttpMethod,
      Request as HttpRequest,
      Websocket,
      fetch,
      websocket_connect,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   settings::{
      Kind as SettingKind,
      Spec,
      SwitchSpec,
   },
   stores::{
      Cell as StoreCell,
      sql,
   },
};

const CHANNEL_INFO: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.name'), \
                            json_extract(CAST(v AS TEXT), '$.type'), \
                            json_extract(CAST(v AS TEXT), '$.recipients') FROM channels \
                            WHERE k LIKE ?1 LIMIT 1";
const CHANNEL_EXACT: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.name'), \
                             json_extract(CAST(v AS TEXT), '$.type'), \
                             json_extract(CAST(v AS TEXT), '$.recipients') FROM channels \
                             WHERE k = ?1 LIMIT 1";
const USER_NAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.global_name'), \
                         json_extract(CAST(v AS TEXT), '$.username') FROM users WHERE k = ?1 LIMIT 1";
const GUILD_NAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM guilds WHERE k = ?1 LIMIT 1";
const GUILD_ROLES: &str = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ?1 LIMIT 1";
const MEMBER_ROLES: &str = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members \
                            WHERE k = ?1 LIMIT 1";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "webSocketPort",
      title = "Websocket port",
      description = "Port XSOverlay listens on, on this computer",
      default = 42070.0
   )]
   port:                f64,
   #[setting(
      key = "botNotifications",
      title = "Bot notifications",
      description = "Allow bot notifications",
      default = false
   )]
   bots:                bool,
   #[setting(
      key = "serverNotifications",
      title = "Server notifications",
      description = "Allow server messages that ping you",
      default = true
   )]
   servers:             bool,
   #[setting(
      key = "dmNotifications",
      title = "DM notifications",
      description = "Allow direct message notifications",
      default = true
   )]
   dms:                 bool,
   #[setting(
      key = "groupDmNotifications",
      title = "Group DM notifications",
      description = "Allow group DM notifications",
      default = true
   )]
   group_dms:           bool,
   #[setting(
      key = "callNotifications",
      title = "Call notifications",
      description = "Allow incoming call notifications",
      default = true
   )]
   calls:               bool,
   #[setting(
      key = "pingColor",
      title = "User mention colour",
      description = "Colour for @mentions in VR, like #7289DA",
      default = "#7289da"
   )]
   ping_color:          String,
   #[setting(
      key = "channelPingColor",
      title = "Channel mention colour",
      description = "Colour for #channel mentions in VR, like #8A2BE2",
      default = "#8a2be2"
   )]
   channel_ping_color:  String,
   #[setting(
      key = "soundPath",
      title = "Notification sound",
      description = "Sound name XSOverlay plays (default, warning or error)",
      default = "default"
   )]
   sound_path:          String,
   #[setting(
      key = "timeout",
      title = "Notification duration (secs)",
      description = "How long a notification stays, when length-based timing is off",
      default = 3.0
   )]
   timeout:             f64,
   #[setting(
      key = "lengthBasedTimeout",
      title = "Length-based duration",
      description = "Extend duration with message length",
      default = true
   )]
   length_based:        bool,
   #[setting(
      key = "opacity",
      title = "Notification opacity",
      description = "How see-through VR notifications are, 0 to 1",
      default = 1.0
   )]
   opacity:             f64,
   #[setting(
      key = "volume",
      title = "Volume",
      description = "Notification volume in VR, 0 to 1",
      default = 0.2
   )]
   volume:              f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Messages,
   Calls,
   Connect,
   Pump,
}

#[derive(Default)]
struct State {
   socket:   Option<Websocket>,
   channels: HashMap<u64, ChannelInfo>,
   users:    HashMap<u64, String>,
   guilds:   HashMap<u64, String>,
   roles:    HashMap<u64, Vec<(u64, String, String)>>,
   my_roles: HashMap<u64, HashSet<u64>>,
   subs:     Vec<Subscription>,
}

#[derive(Clone)]
struct ChannelInfo {
   name:       String,
   kind:       u32,
   guild:      Option<u64>,
   recipients: Vec<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn padded(id: u64) -> String {
   format!("{id:020}")
}

fn cell_text(cell: Option<&StoreCell>) -> Option<String> {
   match cell {
      Some(StoreCell::Text(text)) => Some(text.clone()),
      Some(StoreCell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(StoreCell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

fn switch(key: &'static str, title: &'static str, description: &'static str, default: bool) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind: SettingKind::Switch(SwitchSpec { default, holds: None }),
   }
}

fn text(key: &'static str, title: &'static str, description: &'static str, default: &str) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind: SettingKind::Text(default.to_owned()),
   }
}

fn number(key: &'static str, title: &'static str, description: &'static str, default: f64) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind: SettingKind::Number(default),
   }
}

/// The settings page, with the original's test button at the end.
fn define_page() {
   sunbird::plugin::settings::define(&[
      number("webSocketPort", "Websocket port", "Port XSOverlay listens on, on this computer", 42070.0),
      switch("botNotifications", "Bot notifications", "Allow bot notifications", false),
      switch("serverNotifications", "Server notifications", "Allow server messages that ping you", true),
      switch("dmNotifications", "DM notifications", "Allow direct message notifications", true),
      switch("groupDmNotifications", "Group DM notifications", "Allow group DM notifications", true),
      switch("callNotifications", "Call notifications", "Allow incoming call notifications", true),
      text("pingColor", "User mention colour", "Colour for @mentions in VR, like #7289DA", "#7289da"),
      text(
         "channelPingColor",
         "Channel mention colour",
         "Colour for #channel mentions in VR, like #8A2BE2",
         "#8a2be2",
      ),
      text(
         "soundPath",
         "Notification sound",
         "Sound name XSOverlay plays (default, warning or error)",
         "default",
      ),
      number(
         "timeout",
         "Notification duration (secs)",
         "How long a notification stays, when length-based timing is off",
         3.0,
      ),
      switch(
         "lengthBasedTimeout",
         "Length-based duration",
         "Extend duration with message length",
         true,
      ),
      number("opacity", "Notification opacity", "How see-through VR notifications are, 0 to 1", 1.0),
      number("volume", "Volume", "Notification volume in VR, 0 to 1", 0.2),
      Spec {
         key: "testNotif".to_owned(),
         title: "Send test notification".to_owned(),
         description: Some("Send a test notification to XSOverlay now".to_owned()),
         kind: SettingKind::Button(None),
      },
   ]);
}

fn port(options: &Options) -> u16 {
   if options.port.is_finite() && options.port >= 1.0 {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to port range")]
      let value = options.port.min(65_535.0) as u16;
      if value > 0 {
         return value;
      }
   }
   42070
}

fn kick_connect() {
   let generation = GENERATION.get() + 1;
   GENERATION.set(generation);
   defer(Hook::Connect.into(), generation);
}

async fn channel_info(channel: u64) -> ChannelInfo {
   if let Some(info) = STATE.with_borrow(|state| state.channels.get(&channel).cloned()) {
      return info;
   }
   let like = format!("%:{}", padded(channel));
   let mut rows = sql(CHANNEL_INFO.to_owned(), vec![like])
      .await
      .map(|found| found.rows)
      .unwrap_or_default();
   if rows.is_empty()
      && let Ok(found) = sql(CHANNEL_EXACT.to_owned(), vec![padded(channel)]).await
   {
      rows = found.rows;
   }
   let info = rows.first().map_or_else(
      || ChannelInfo {
         name: String::new(),
         kind: 0,
         guild: None,
         recipients: Vec::new(),
      },
      |row| {
         let key = cell_text(row.first()).unwrap_or_default();
         let guild = key
            .split(':')
            .next()
            .and_then(|head| head.trim_start_matches('0').parse::<u64>().ok())
            .filter(|guild| *guild != 0);
         let recipients = cell_text(row.get(3))
            .and_then(|text| Value::parse(&text))
            .map(|list| {
               list.items()
                  .iter()
                  .filter_map(|id| id.unsigned())
                  .collect()
            })
            .unwrap_or_default();
         ChannelInfo {
            name: cell_text(row.get(1)).unwrap_or_default(),
            kind: cell_text(row.get(2)).and_then(|text| text.parse().ok()).unwrap_or(0),
            guild,
            recipients,
         }
      },
   );
   STATE.with_borrow_mut(|state| {
      if state.channels.len() >= 5000 {
         state.channels.clear();
      }
      state.channels.insert(channel, info.clone());
   });
   info
}

async fn user_name(user: u64) -> String {
   if let Some(name) = STATE.with_borrow(|state| state.users.get(&user).cloned()) {
      return name;
   }
   let name = sql(USER_NAME.to_owned(), vec![padded(user)])
      .await
      .ok()
      .and_then(|found| {
         found.rows.first().and_then(|row| {
            cell_text(row.first())
               .filter(|text| !text.is_empty())
               .or_else(|| cell_text(row.get(1)))
         })
      })
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      if state.users.len() >= 5000 {
         state.users.clear();
      }
      state.users.insert(user, name.clone());
   });
   name
}

async fn guild_name(guild: u64) -> String {
   if let Some(name) = STATE.with_borrow(|state| state.guilds.get(&guild).cloned()) {
      return name;
   }
   let name = sql(GUILD_NAME.to_owned(), vec![padded(guild)])
      .await
      .ok()
      .and_then(|found| found.rows.first().and_then(|row| cell_text(row.first())))
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      state.guilds.insert(guild, name.clone());
   });
   name
}

async fn roles_of(guild: u64) -> Vec<(u64, String, String)> {
   if let Some(roles) = STATE.with_borrow(|state| state.roles.get(&guild).cloned()) {
      return roles;
   }
   let mut roles = Vec::new();
   if let Ok(found) = sql(GUILD_ROLES.to_owned(), vec![padded(guild)]).await
      && let Some(text) = found.rows.first().and_then(|row| cell_text(row.first()))
      && let Some(list) = Value::parse(&text)
   {
      for role in list.items() {
         let Some(id) = role.get("id").and_then(|id| id.unsigned()) else {
            continue;
         };
         let name = role.get("name").and_then(|name| name.text()).unwrap_or_default();
         let colour = role
            .get("colors")
            .and_then(|colors| colors.get("primary_color").and_then(|c| c.unsigned()))
            .or_else(|| role.get("color").and_then(|c| c.unsigned()))
            .unwrap_or(0);
         roles.push((id, name, format!("#{:06X}", colour & 0xFF_FFFF)));
      }
   }
   STATE.with_borrow_mut(|state| {
      state.roles.insert(guild, roles.clone());
   });
   roles
}

async fn my_roles(guild: u64, me: u64) -> HashSet<u64> {
   if let Some(roles) = STATE.with_borrow(|state| state.my_roles.get(&guild).cloned()) {
      return roles;
   }
   let key = format!("{}:{}", padded(guild), padded(me));
   let roles: HashSet<u64> = sql(MEMBER_ROLES.to_owned(), vec![key])
      .await
      .ok()
      .and_then(|found| found.rows.first().and_then(|row| cell_text(row.first())))
      .and_then(|text| Value::parse(&text))
      .map(|list| list.items().iter().filter_map(|id| id.unsigned()).collect())
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      state.my_roles.insert(guild, roles.clone());
   });
   roles
}

/// Sends one ApiObject to XSOverlay. Without a socket the notification is
/// dropped; the connect loop keeps trying in the background.
fn send_inner(inner: &str) {
   let text = logic::api_object(inner);
   let failed = STATE.with_borrow_mut(|state| {
      let Some(socket) = state.socket.as_ref() else {
         return false;
      };
      socket.send(&text).is_err()
   });
   if failed {
      STATE.with_borrow_mut(|state| state.socket = None);
      kick_connect();
   }
}

fn send_other(title: &str, content: &str) {
   let options = Options::load();
   let inner = logic::notification(
      title,
      content,
      None,
      logic::timeout(content.len(), options.length_based, options.timeout),
      logic::height(content.len()),
      options.opacity,
      options.volume,
      &options.sound_path,
   );
   send_inner(&inner);
}

/// Pulls the ids out of `<@id>`, `<@&id>` and `<#id>` spans, for name lookups.
fn mention_ids(text: &str) -> (Vec<u64>, Vec<u64>, Vec<u64>) {
   let mut users = Vec::new();
   let mut roles = Vec::new();
   let mut channels = Vec::new();
   let mut rest = text;
   while let Some(open) = rest.find('<') {
      let after = &rest[open + 1..];
      let Some(close) = after.find('>') else { break };
      let inside = &after[..close];
      if let Some(id) = inside.strip_prefix("&").and_then(|digits| digits.parse::<u64>().ok()) {
         roles.push(id);
      } else if let Some(id) = inside.strip_prefix('#').and_then(|digits| digits.parse::<u64>().ok()) {
         channels.push(id);
      } else if let Ok(id) = inside.strip_prefix('!').unwrap_or(inside).parse::<u64>() {
         users.push(id);
      }
      rest = &after[close + 1..];
   }
   (users, roles, channels)
}

fn unsigned_list(json: &Value, key: &str) -> Vec<u64> {
   json.get(key)
      .map(|list| {
         if list.kind() == Kind::Array {
            list.items().iter().filter_map(|item| item.unsigned()).collect()
         } else {
            Vec::new()
         }
      })
      .unwrap_or_default()
}

async fn avatar_icon(author: u64, avatar: &str) -> Option<String> {
   if avatar.is_empty() {
      return None;
   }
   let url = format!("https://cdn.discordapp.com/avatars/{author}/{avatar}.png?size=128");
   let response = fetch(HttpRequest {
      method: HttpMethod::Get,
      url,
      headers: Vec::new(),
      body: None,
   })
   .await
   .ok()?;
   (response.status == 200).then(|| logic::base64(&response.body))
}

async fn handle_message(json: &Value) {
   let options = Options::load();
   let me = current_user().unwrap_or(0);
   let Some(author) = json.get("author") else { return };
   let author_id = author.get("id").and_then(|id| id.unsigned()).unwrap_or(0);
   let is_bot = author.get("bot").and_then(|bot| bot.boolean()).unwrap_or(false);
   let channel_id = json.get("channel_id").and_then(|id| id.unsigned()).unwrap_or(0);
   let info = channel_info(channel_id).await;
   let guild = json
      .get("guild_id")
      .and_then(|id| id.unsigned())
      .or(info.guild);
   let place = match info.kind {
      1 => Place::Direct,
      3 => Place::GroupDirect,
      _ => Place::Guild,
   };
   // My own role list decides role-mention pings in a guild.
   let mine_roles = match guild {
      Some(guild) if place == Place::Guild => my_roles(guild, me).await,
      _ => HashSet::new(),
   };
   let mention_roles = unsigned_list(json, "mention_roles");
   let facts = logic::Facts {
      mine: author_id == me && me != 0,
      bot: is_bot,
      place,
      mentions_me: unsigned_list(json, "mentions").contains(&me),
      mention_everyone: json
         .get("mention_everyone")
         .and_then(|flag| flag.boolean())
         .unwrap_or(false),
      mention_role_mine: mention_roles.iter().any(|role| mine_roles.contains(role)),
   };
   let switches = logic::Switches {
      bots: options.bots,
      servers: options.servers,
      dms: options.dms,
      group_dms: options.group_dms,
   };
   if !logic::should_notify(&facts, &switches) {
      return;
   }

   let author_name = user_name(author_id).await;
   let author_label = if author_name.is_empty() {
      author.get("username").and_then(|name| name.text()).unwrap_or_default()
   } else {
      author_name
   };
   let title = if let Some(guild) = guild.filter(|_| place == Place::Guild) {
      format!("{author_label} ({}, #{})", guild_name(guild).await, info.name)
   } else {
      match place {
         Place::Direct => author_label.clone(),
         Place::GroupDirect => {
            let whereabouts = if !info.name.is_empty() {
               info.name.clone()
            } else {
               let mut names = Vec::new();
               for recipient in &info.recipients {
                  let name = user_name(*recipient).await;
                  if !name.is_empty() {
                     names.push(name);
                  }
               }
               names.join(", ")
            };
            format!("{author_label} ({whereabouts})")
         },
         Place::Guild => author_label.clone(),
      }
   };
   let title = if json.get("referenced_message").is_some() || json.get("message_reference").is_some() {
      format!("{title} (reply)")
   } else {
      title
   };

   let mut content = json.get("content").and_then(|text| text.text()).unwrap_or_default();
   let embeds = json
      .get("embeds")
      .is_some_and(|list| list.kind() == Kind::Array && !list.items().is_empty());
   if embeds {
      content.push_str(" [embed] ");
      if content.trim() == "[embed]" {
         content = "sent message embed(s)".to_owned();
      }
   }
   let stickers = json
      .get("sticker_items")
      .is_some_and(|list| list.kind() == Kind::Array && !list.items().is_empty());
   if stickers {
      content.push_str(" [sticker] ");
      if content.trim() == "[sticker]" {
         content = "sent a sticker".to_owned();
      }
   }
   if let Some(attachments) = json.get("attachments")
      && attachments.kind() == Kind::Array
   {
      let items = attachments.items();
      for item in &items {
         let kind = item.get("content_type").and_then(|kind| kind.text()).unwrap_or_default();
         let filename = item.get("filename").and_then(|name| name.text()).unwrap_or_default();
         if kind.starts_with("image") {
            content.push_str(&format!(" [image: {filename}] "));
         }
      }
      for item in &items {
         let kind = item.get("content_type").and_then(|kind| kind.text()).unwrap_or_default();
         let filename = item.get("filename").and_then(|name| name.text()).unwrap_or_default();
         if !kind.starts_with("image") {
            content.push_str(&format!(" [attachment: {filename}] "));
         }
      }
   }

   let (user_ids, role_ids, channel_ids) = mention_ids(&content);
   let mut names = HashMap::new();
   for id in user_ids {
      names.entry(id).or_insert_with(String::new);
   }
   for id in names.keys().copied().collect::<Vec<_>>() {
      let name = user_name(id).await;
      names.insert(id, name);
   }
   let ping = logic::colour_code(&options.ping_color);
   content = logic::user_mentions(&content, &ping, &names);
   if let Some(guild) = guild {
      let mut role_map = HashMap::new();
      if !role_ids.is_empty() {
         let wanted: HashSet<u64> = role_ids.iter().copied().collect();
         for (id, name, colour) in roles_of(guild).await {
            if wanted.contains(&id) {
               role_map.insert(id, (name, colour));
            }
         }
      }
      content = logic::role_mentions(&content, &role_map);
   }
   content = logic::emotes(&content);
   if !channel_ids.is_empty() {
      let mut channel_names = HashMap::new();
      for id in channel_ids {
         channel_names.insert(id, channel_info(id).await.name);
      }
      let channel_colour = logic::colour_code(&options.channel_ping_color);
      content = logic::channel_mentions(&content, &channel_colour, &channel_names);
   }

   let avatar = author.get("avatar").and_then(|avatar| avatar.text()).unwrap_or_default();
   let icon = avatar_icon(author_id, &avatar).await;
   let inner = logic::notification(
      &title,
      &content,
      icon.as_deref(),
      logic::timeout(content.len(), options.length_based, options.timeout),
      logic::height(content.len()),
      options.opacity,
      options.volume,
      &options.sound_path,
   );
   send_inner(&inner);
}

struct XsOverlay;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [http, gateway, discord_read],
   description: "Forwards Discord notifications to XSOverlay, for easy viewing in VR",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for XsOverlay {
   async fn init() -> Result<(), String> {
      define_page();
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subs = vec![
         subscribe(Hook::Messages.into(), "MESSAGE_CREATE", all).map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Calls.into(), "CALL_CREATE", all).map_err(|err| format!("{err:?}"))?,
      ];
      STATE.with_borrow_mut(|state| {
         state.subs = subs;
      });
      kick_connect();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if key == OptionsKey::Port {
         STATE.with_borrow_mut(|state| state.socket = None);
         kick_connect();
      }
   }

   async fn setting_pressed(key: String) {
      if key == "testNotif" {
         send_other("Hello from Vendor!", "This is a test notification! explode");
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Messages => handle_message(&json).await,
         Hook::Calls => {
            if !Options::load().calls {
               return;
            }
            let me = current_user().unwrap_or(0);
            let ringing = unsigned_list(&json, "ringing");
            if me != 0 && ringing.contains(&me) {
               let channel_id = json.get("channel_id").and_then(|id| id.unsigned()).unwrap_or(0);
               let name = channel_info(channel_id).await.name;
               let who = if name.is_empty() { "Someone".to_owned() } else { name };
               send_other(&format!("{who} is calling you..."), "Incoming call");
            }
         },
         _ => {},
      }
   }

   async fn deferred(tag: Hook, generation: u64) {
      match tag {
         Hook::Connect => {
            loop {
               if GENERATION.get() != generation {
                  return;
               }
               let url = format!("ws://127.0.0.1:{}/?client=Equicord", port(&Options::load()));
               match websocket_connect(url).await {
                  Ok(socket) => {
                     STATE.with_borrow_mut(|state| state.socket = Some(socket));
                     defer(Hook::Pump.into(), generation);
                     return;
                  },
                  Err(err) => {
                     write(
                        Level::Warn,
                        &format!("XSOverlay: could not connect ({})", err.name()),
                     );
                  },
               }
               sleep(5_000).await;
            }
         },
         Hook::Pump => {
            loop {
               if GENERATION.get() != generation {
                  return;
               }
               let outcome = STATE.with_borrow(|state| {
                  state.socket.as_ref().map(|socket| socket.recv())
               });
               match outcome {
                  None => return,
                  Some(Ok(sunbird::plugin::http::RecvResult::Waiting)) => sleep(100).await,
                  Some(Ok(sunbird::plugin::http::RecvResult::Closed)) => break,
                  Some(Ok(sunbird::plugin::http::RecvResult::Text(_))) => {},
                  Some(Err(_)) => break,
               }
            }
            STATE.with_borrow_mut(|state| state.socket = None);
            if GENERATION.get() == generation {
               defer(Hook::Connect.into(), generation);
            }
         },
         _ => {},
      }
   }
}
