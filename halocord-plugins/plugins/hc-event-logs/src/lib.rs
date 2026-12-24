//! Event Logs: one searchable log of pings, edited and deleted messages, voice
//! changes, friend changes and server joins, leaves, bans and timeouts, opened
//! from a title bar button that counts what is new.
//!
//! Not here, on purpose: the text of deleted messages and the old text of
//! edited ones. EventLogs kept both from a message cache; this log says who,
//! where and when, and keeps an edit's new text, which everyone can still read.

mod logic;
mod tracker;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Entry,
   FILTERS,
   Filter,
   Kind as LogKind,
   Log,
   PAGE,
};
use sunbird::plugin::{
   gateway::{
      Filter as GatewayFilter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      local_offset,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      Input,
      InputStyle,
      Mounted,
      Node,
      Scroll,
      Select,
      SelectEntry,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_shortcut,
      choose,
      copy,
      mount,
      navigate,
      open_dialog,
      save_file,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};
use hcs_logic::voice::Change;
use tracker::{
   EVENTS,
   Moved,
   Tracker,
   id,
};

const KEY: &str = "EventLogs_logs";
const SAVE_DELAY_MS: u32 = 2000;
const SEARCH_DELAY_MS: u32 = 200;
const REDRAW_DELAY_MS: u32 = 300;
const PEOPLE_MAX: usize = 5000;
const MESSAGES_MAX: usize = 5000;
const TEXT_MAX: usize = 500;

/// Tags 0 to 8 are the tracker's reads, in `EVENTS` order.
const MESSAGE_NEW: u32 = 20;
const MESSAGE_EDIT: u32 = 21;
const MESSAGE_GONE: u32 = 22;
const MESSAGES_GONE: u32 = 23;
const FRIEND: u32 = 24;
const FRIEND_GONE: u32 = 25;
const MEMBER_NEW: u32 = 26;
const MEMBER_GONE: u32 = 27;
const MEMBER_EDIT: u32 = 28;
const BAN: u32 = 29;
const UNBAN: u32 = 30;
const HEADER: u32 = 40;
const SHORTCUT: u32 = 41;
const DIALOG: u32 = 42;
const PICK_FILTER: u32 = 43;
const PICK_SERVER: u32 = 44;
const SEARCH: u32 = 45;
const BACK: u32 = 46;
const NEXT: u32 = 47;
const EXPORT: u32 = 48;
const CLEAR: u32 = 49;
const SAVE: u32 = 50;
const SEARCHED: u32 = 51;
const REDRAW: u32 = 52;
/// Each shown row's actions button: `ROW` plus its place on the page.
const ROW: u32 = 100;

/// Only these tracker reads are live changes; the rest load what Discord had.
const LIVE: [usize; 2] = [4, 5];
const ALL_SERVERS: &str = "all";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "maxLogs",
      title = "Entries kept",
      description = "The newest entries to keep, 0 for no limit",
      default = 10000.0
   )]
   max_logs:       f64,
   #[setting(
      key = "logPings",
      title = "Pings",
      description = "Log messages that mention you",
      default = true
   )]
   pings:          bool,
   #[setting(
      key = "logMessages",
      title = "Edits and deletes",
      description = "Log edited and deleted messages: who, where and when",
      default = true
   )]
   messages:       bool,
   #[setting(
      key = "logVoice",
      title = "Voice",
      description = "Log joins, leaves, moves, mutes, cameras and streams",
      default = true
   )]
   voice:          bool,
   #[setting(
      key = "voiceEverywhere",
      title = "Voice in every server",
      description = "Log voice changes in every server, not only in the call you are in",
      default = true
   )]
   voice_all:      bool,
   #[setting(
      key = "logFriends",
      title = "Friends",
      description = "Log friends added and removed, requests and blocks",
      default = true
   )]
   friends:        bool,
   #[setting(
      key = "logServers",
      title = "Servers",
      description = "Log members joining and leaving, bans and timeouts where Discord sends them",
      default = true
   )]
   servers:        bool,
   #[setting(
      key = "headerButton",
      title = "Title bar button",
      description = "A button in the title bar that opens the log and counts new pings and \
                     friend changes",
      default = true
   )]
   header_button:  bool,
   #[setting(
      key = "showAvatars",
      title = "Avatars",
      description = "Show each person's avatar in the log",
      default = true
   )]
   show_avatars:   bool,
   #[setting(
      key = "clock24",
      title = "24-hour clock",
      description = "Show log times as 18:05 instead of 6:05 PM",
      default = false
   )]
   clock24:        bool,
   #[setting(
      key = "shortcut",
      title = "Shortcut",
      description = "Opens the log, like Ctrl+Shift+E. Empty for none",
      default = ""
   )]
   shortcut:       String,
}

impl Options {
   fn max(&self) -> usize {
      self.max_logs.clamp(0.0, 1_000_000.0) as usize
   }
}

#[derive(Clone, Default)]
struct Person {
   name:   String,
   avatar: Option<String>,
}

#[derive(Clone, Copy)]
struct Sent {
   author: u64,
   guild:  Option<u64>,
}

struct View {
   filter: Filter,
   guild:  Option<u64>,
   query:  String,
   page:   usize,
}

impl Default for View {
   fn default() -> Self {
      Self {
         filter: Filter::All,
         guild:  None,
         query:  String::new(),
         page:   0,
      }
   }
}

struct Open {
   scroll:  Node,
   list:    Node,
   pages:   Node,
   /// The rows on the page, for their actions buttons.
   shown:   Vec<Entry>,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   tracker:     Tracker,
   log:         Log,
   people:      HashMap<u64, Person>,
   servers:     HashMap<u64, String>,
   rooms:       HashMap<u64, String>,
   sent:        HashMap<u64, Sent>,
   sent_order:  VecDeque<u64>,
   edits:       HashMap<u64, String>,
   relations:   HashMap<u64, u64>,
   timeouts:    HashMap<(u64, u64), String>,
   mine:        Option<u64>,
   save_turn:   u64,
   search_turn: u64,
   redraw_turn: u64,
   hooks:       Vec<Subscription>,
   header:      Option<(Node, Mounted)>,
   shortcut:    Option<Mounted>,
   view:        View,
   open:        Option<Open>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json
      .get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

fn person(user: &Value) -> Option<(u64, Person)> {
   let name = text(user, "global_name").or_else(|| text(user, "username"))?;
   Some((id(user, "id")?, Person {
      name,
      avatar: text(user, "avatar"),
   }))
}

impl State {
   fn remember(&mut self, user: &Value) {
      let Some((id, person)) = person(user) else {
         return;
      };
      if self.people.len() >= PEOPLE_MAX
         && !self.people.contains_key(&id)
         && let Some(&gone) = self.people.keys().next()
      {
         self.people.remove(&gone);
      }
      self.people.insert(id, person);
   }

   fn name(&self, user: u64) -> String {
      self
         .people
         .get(&user)
         .map(|person| person.name.clone())
         .unwrap_or_default()
   }

   fn guild_names(&mut self, guild: &Value) {
      let Some(guild_id) = id(guild, "id") else {
         return;
      };
      let name = text(guild, "name").or_else(|| guild.get("properties").and_then(|props| text(&props, "name")));
      if let Some(name) = name {
         self.servers.insert(guild_id, name);
      }
      for channel in items(guild, "channels").iter().chain(items(guild, "threads").iter()) {
         self.room(channel);
      }
   }

   fn room(&mut self, channel: &Value) {
      if let (Some(channel), Some(name)) = (id(channel, "id"), text(channel, "name")) {
         self.rooms.insert(channel, name);
      }
   }

   /// Names and relationships from what a read carries.
   fn learn(&mut self, index: usize, json: &Value) {
      match index {
         0 => {
            self.rooms.clear();
            self.relations.clear();
            if let Some(user) = json.get("user") {
               self.remember(&user);
            }
            for user in items(json, "users") {
               self.remember(&user);
            }
            for row in items(json, "relationships") {
               if let (Some(user), Some(kind)) = (
                  id(&row, "id").or_else(|| id(&row, "user_id")),
                  row.get("type").and_then(|kind| kind.unsigned()),
               ) {
                  self.relations.insert(user, kind);
               }
               if let Some(user) = row.get("user") {
                  self.remember(&user);
               }
            }
            for guild in items(json, "guilds") {
               self.guild_names(&guild);
            }
         },
         1 => {
            for guild in items(json, "guilds") {
               self.guild_names(&guild);
            }
         },
         2 => self.guild_names(json),
         4 => {
            if let Some(user) = json.get("member").and_then(|member| member.get("user")) {
               self.remember(&user);
            }
         },
         5 => {
            for state in items(json, "updated_voice_states") {
               if let Some(user) = state.get("member").and_then(|member| member.get("user")) {
                  self.remember(&user);
               }
            }
         },
         6 | 7 => self.room(json),
         _ => {},
      }
   }

   /// Fills in names and adds the entry.
   fn log(&mut self, mut entry: Entry, options: &Options) {
      if entry.name.is_empty() {
         entry.name = self.name(entry.user);
      }
      if let Some(channel) = entry.channel
         && entry.room.is_empty()
      {
         entry.room = self
            .rooms
            .get(&channel)
            .cloned()
            .or_else(|| self.tracker.rooms.get(&channel).map(|room| room.name.clone()))
            .unwrap_or_default();
      }
      if let Some(guild) = entry.guild
         && entry.server.is_empty()
      {
         entry.server = self.servers.get(&guild).cloned().unwrap_or_default();
      }
      entry.text = logic::short(&entry.text, TEXT_MAX);
      let notifies = entry.unread;
      self.log.push(entry, options.max());
      self.save_turn += 1;
      defer(SAVE, self.save_turn);
      if notifies {
         self.badge();
      }
      if self.open.is_some() {
         self.redraw_turn += 1;
         defer(REDRAW, self.redraw_turn);
      }
   }

   fn voice(&mut self, index: usize, json: &Value, options: &Options) {
      let moves = self.tracker.read(index, json);
      let me = current_user();
      let mine_before = self.mine;
      self.mine = me.and_then(|me| self.tracker.seats.find(me).map(|(_, seat)| seat.channel));
      if !LIVE.contains(&index) || !options.voice {
         return;
      }
      let at = now();
      for Moved { guild, user, old, new } in merged(moves) {
         let mine = Some(user) == me
            || [old.map(|seat| seat.channel), new.map(|seat| seat.channel)]
               .into_iter()
               .flatten()
               .any(|channel| Some(channel) == mine_before || Some(channel) == self.mine);
         if !mine && !options.voice_all {
            continue;
         }
         for change in hcs_logic::voice::changes(old.as_ref(), new.as_ref()) {
            let (kind, channel, words) = self.words(change, old.map(|seat| seat.channel), new.map(|seat| seat.channel));
            let entry = Entry {
               channel,
               guild: (guild != 0).then_some(guild),
               text: words,
               mine,
               ..Entry::new(kind, at, user)
            };
            self.log(entry, options);
         }
      }
   }

   fn room_name(&self, channel: u64) -> String {
      self
         .tracker
         .rooms
         .get(&channel)
         .map(|room| room.name.clone())
         .or_else(|| self.rooms.get(&channel).cloned())
         .unwrap_or_else(|| "a call".to_owned())
   }

   fn words(&self, change: Change, old: Option<u64>, new: Option<u64>) -> (LogKind, Option<u64>, String) {
      let on_off = |on: bool, yes: &str, no: &str| if on { yes.to_owned() } else { no.to_owned() };
      let channel = new.or(old);
      match change {
         Change::Join(room) => (LogKind::VoiceJoin, Some(room), format!("Joined {}", self.room_name(room))),
         Change::Leave(room) => (LogKind::VoiceLeave, Some(room), format!("Left {}", self.room_name(room))),
         Change::Move { from, to } => {
            (LogKind::VoiceMove, Some(to), format!("{} → {}", self.room_name(from), self.room_name(to)))
         },
         Change::SelfMute(on) => (LogKind::VoiceMute, channel, on_off(on, "Mic muted", "Mic unmuted")),
         Change::SelfDeafen(on) => {
            (LogKind::VoiceDeaf, channel, on_off(on, "Headphones muted", "Headphones unmuted"))
         },
         Change::ServerMute(on) => {
            (LogKind::VoiceModMute, channel, on_off(on, "Muted by staff", "Unmuted by staff"))
         },
         Change::ServerDeafen(on) => {
            (LogKind::VoiceModMute, channel, on_off(on, "Deafened by staff", "Undeafened by staff"))
         },
         Change::Video(on) => (LogKind::VoiceCamera, channel, on_off(on, "Camera on", "Camera off")),
         Change::Stream(on) => (LogKind::VoiceStream, channel, on_off(on, "Stream started", "Stream stopped")),
      }
   }

   fn message_new(&mut self, json: &Value, options: &Options) {
      let (Some(message), Some(channel)) = (id(json, "id"), id(json, "channel_id")) else {
         return;
      };
      let guild = id(json, "guild_id");
      let Some(author) = json.get("author") else {
         return;
      };
      self.remember(&author);
      let Some(author) = id(&author, "id") else {
         return;
      };
      if self.sent_order.len() >= MESSAGES_MAX
         && let Some(gone) = self.sent_order.pop_front()
      {
         self.sent.remove(&gone);
         self.edits.remove(&gone);
      }
      self.sent_order.push_back(message);
      self.sent.insert(message, Sent { author, guild });
      let Some(me) = current_user() else {
         return;
      };
      if !options.pings || author == me {
         return;
      }
      let pinged = items(json, "mentions")
         .iter()
         .any(|user| id(user, "id") == Some(me));
      if pinged {
         let entry = Entry {
            channel: Some(channel),
            guild,
            message: Some(message),
            text: text(json, "content").unwrap_or_default(),
            ..Entry::new(LogKind::Ping, now(), author)
         };
         self.log(entry, options);
      }
   }

   fn message_edit(&mut self, json: &Value, options: &Options) {
      if !options.messages {
         return;
      }
      let (Some(message), Some(channel), Some(edited), Some(content)) = (
         id(json, "id"),
         id(json, "channel_id"),
         text(json, "edited_timestamp"),
         text(json, "content"),
      ) else {
         return;
      };
      // Embeds load in as updates with the same edit time: one entry per edit.
      if self.edits.get(&message) == Some(&edited) {
         return;
      }
      self.edits.insert(message, edited);
      let author = json.get("author");
      if let Some(author) = &author {
         self.remember(author);
      }
      let user = author
         .and_then(|author| id(&author, "id"))
         .or_else(|| self.sent.get(&message).map(|sent| sent.author))
         .unwrap_or(0);
      let entry = Entry {
         channel: Some(channel),
         guild: id(json, "guild_id"),
         message: Some(message),
         text: format!("Now: {content}"),
         ..Entry::new(LogKind::Edit, now(), user)
      };
      self.log(entry, options);
   }

   fn message_gone(&mut self, message: u64, channel: u64, guild: Option<u64>, options: &Options) {
      let sent = self.sent.remove(&message);
      self.edits.remove(&message);
      let entry = Entry {
         channel: Some(channel),
         guild: guild.or(sent.and_then(|sent| sent.guild)),
         message: Some(message),
         text: "Message deleted".to_owned(),
         ..Entry::new(LogKind::Delete, now(), sent.map_or(0, |sent| sent.author))
      };
      self.log(entry, options);
   }

   fn friend(&mut self, json: &Value, gone: bool, options: &Options) {
      let Some(user) = id(json, "id").or_else(|| id(json, "user_id")) else {
         return;
      };
      if let Some(person) = json.get("user") {
         self.remember(&person);
      }
      let kind = json
         .get("type")
         .and_then(|kind| kind.unsigned())
         .or_else(|| self.relations.get(&user).copied())
         .unwrap_or(1);
      if gone {
         self.relations.remove(&user);
      } else {
         self.relations.insert(user, kind);
      }
      if !options.friends {
         return;
      }
      let (log_kind, words) = match (gone, kind) {
         (false, 2) => (LogKind::Block, "Blocked"),
         (false, 3) => (LogKind::FriendRequest, "Request received"),
         (false, 4) => (LogKind::FriendRequest, "Request sent"),
         (false, _) => (LogKind::FriendAdd, "Friend added"),
         (true, 2) => (LogKind::Unblock, "Unblocked"),
         (true, 3 | 4) => (LogKind::RequestCancel, "Request cancelled"),
         (true, _) => (LogKind::FriendRemove, "Friend removed"),
      };
      let entry = Entry {
         text: words.to_owned(),
         ..Entry::new(log_kind, now(), user)
      };
      self.log(entry, options);
   }

   fn member(&mut self, json: &Value, kind: LogKind, words: &str, options: &Options) {
      let Some(user_json) = json.get("user") else {
         return;
      };
      self.remember(&user_json);
      let (Some(user), Some(guild)) = (id(&user_json, "id"), id(json, "guild_id")) else {
         return;
      };
      if !options.servers {
         return;
      }
      let entry = Entry {
         guild: Some(guild),
         text: words.to_owned(),
         ..Entry::new(kind, now(), user)
      };
      self.log(entry, options);
   }

   fn member_edit(&mut self, json: &Value, options: &Options) {
      let Some(user_json) = json.get("user") else {
         return;
      };
      self.remember(&user_json);
      let (Some(user), Some(guild)) = (id(&user_json, "id"), id(json, "guild_id")) else {
         return;
      };
      let Some(until) = text(json, "communication_disabled_until") else {
         self.timeouts.remove(&(guild, user));
         return;
      };
      if self.timeouts.get(&(guild, user)) == Some(&until) {
         return;
      }
      self.timeouts.insert((guild, user), until.clone());
      if !options.servers {
         return;
      }
      let until = until.get(..16).unwrap_or(&until).replace('T', " ");
      let entry = Entry {
         guild: Some(guild),
         text: format!("Timed out until {until} UTC"),
         ..Entry::new(LogKind::Timeout, now(), user)
      };
      self.log(entry, options);
   }

   fn badge(&mut self) {
      let Some((node, _)) = &self.header else {
         return;
      };
      let unread = self.log.unread();
      if let Err(err) = node.update(&Component::Button(header_button(unread))) {
         write(Level::Warn, &format!("header button: {}", err.name()));
      }
   }

   fn header(&mut self, on: bool) {
      if !on {
         self.header = None;
         return;
      }
      if self.header.is_some() {
         return;
      }
      let unread = self.log.unread();
      let made = Node::create(HEADER, &Component::Button(header_button(unread))).and_then(|node| {
         let mounted = mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node))?;
         Ok((node, mounted))
      });
      match made {
         Ok(made) => self.header = Some(made),
         Err(err) => write(Level::Warn, &format!("header button: {}", err.name())),
      }
   }
}

/// One person's first old seat and last new seat in a read, so a reload reads
/// as no change.
fn merged(moves: Vec<Moved>) -> Vec<Moved> {
   let mut out: Vec<Moved> = Vec::with_capacity(moves.len());
   for moved in moves {
      match out.iter_mut().find(|seen| seen.user == moved.user) {
         Some(seen) => seen.new = moved.new,
         None => out.push(moved),
      }
   }
   out.retain(|moved| moved.old != moved.new);
   out
}

fn header_button(unread: usize) -> Button {
   let label = match unread {
      0 => "Event Logs".to_owned(),
      count => format!("Event Logs, {count} new"),
   };
   Button {
      label,
      icon: Some(Icon::Mana("ListView".to_owned())),
      style: ButtonStyle::Icon,
      active: unread > 0,
      disabled: false,
   }
}

fn load() -> Log {
   let mut log = Log::default();
   let Some(saved) = storage::get(KEY).and_then(|json| Value::parse(&json)) else {
      return log;
   };
   if saved.kind() != Kind::Array {
      return log;
   }
   log.entries = saved.items().iter().filter_map(revive).collect();
   log
}

fn revive(json: &Value) -> Option<Entry> {
   let kind = LogKind::from_name(&text(json, "type")?)?;
   let flag = |key: &str| json.get(key).and_then(|value| value.boolean()).unwrap_or(false);
   Some(Entry {
      name: text(json, "name").unwrap_or_default(),
      channel: id(json, "channel"),
      room: text(json, "room").unwrap_or_default(),
      guild: id(json, "guild"),
      server: text(json, "server").unwrap_or_default(),
      message: id(json, "message"),
      text: text(json, "text").unwrap_or_default(),
      mine: flag("mine"),
      unread: flag("unread"),
      ..Entry::new(kind, json.get("at")?.unsigned()?, id(json, "user").unwrap_or(0))
   })
}

fn save() {
   let json = STATE.with_borrow(|state| state.log.to_json());
   if let Err(err) = storage::set(KEY, &json) {
      write(Level::Warn, &format!("could not save the event log: {}", err.name()));
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn label(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn button(tag: u32, text: &str, style: ButtonStyle, disabled: bool) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: text.to_owned(),
      icon: None,
      style,
      active: false,
      disabled,
   }))
}

fn avatar(user: u64, hash: Option<&str>) -> Option<String> {
   let hash = hash.filter(|hash| !hash.is_empty())?;
   let ext = if hash.starts_with("a_") { "gif" } else { "png" };
   Some(format!("https://cdn.discordapp.com/avatars/{user}/{hash}.{ext}?size=64"))
}

fn place(entry: &Entry) -> String {
   match (entry.room.is_empty(), entry.server.is_empty()) {
      (false, false) => format!("#{} in {}", entry.room, entry.server),
      (false, true) if entry.guild.is_none() => "a DM".to_owned(),
      (false, true) => format!("#{}", entry.room),
      (true, false) => entry.server.clone(),
      (true, true) if entry.channel.is_some() && entry.guild.is_none() => "a DM".to_owned(),
      (true, true) => String::new(),
   }
}

fn row(index: usize, entry: &Entry, options: &Options, avatars: &HashMap<u64, Person>) -> Result<Node, UiError> {
   let line = Node::create(DIALOG, &Component::Row(stack(Space::Sm, Align::Center)))?;
   let offset = local_offset(entry.at).unwrap_or(0);
   let when = Node::create(DIALOG, &Component::Column(stack(Space::None, Align::Start)))?;
   when.insert(&Node::create(DIALOG, &label(logic::clock(entry.at, offset, options.clock24), TextStyle::Muted))?, None);
   when.insert(&Node::create(DIALOG, &label(logic::date(entry.at, offset), TextStyle::Muted))?, None);
   line.insert(&when, None);
   if options.show_avatars
      && let Some(url) = avatar(entry.user, avatars.get(&entry.user).and_then(|person| person.avatar.as_deref()))
   {
      line.insert(&Node::create(DIALOG, &Component::Image(Image { url, width: 24, height: 24 }))?, None);
   }
   let words = Node::create(DIALOG, &Component::Column(stack(Space::None, Align::Start)))?;
   let name = if entry.name.is_empty() { "Unknown" } else { entry.name.as_str() };
   let unread = if entry.unread { " · new" } else { "" };
   words.insert(
      &Node::create(DIALOG, &label(format!("{name} · {}{unread}", entry.kind.label()), TextStyle::Label))?,
      None,
   );
   let where_ = place(entry);
   if !where_.is_empty() {
      words.insert(&Node::create(DIALOG, &label(where_, TextStyle::Muted))?, None);
   }
   if !entry.text.is_empty() {
      words.insert(&Node::create(DIALOG, &label(entry.text.clone(), TextStyle::Body))?, None);
   }
   line.insert(&words, None);
   line.insert(&button(ROW + index as u32, "Actions", ButtonStyle::Secondary, false)?, None);
   Ok(line)
}

/// The rows of the page the view is on, and the page line under them.
fn page(state: &mut State, options: &Options) -> Result<(Node, Vec<Entry>, String), UiError> {
   let view = &state.view;
   let found = state.log.view(view.filter, view.guild, &view.query);
   let pages = logic::pages(found.len());
   let at = view.page.min(pages - 1);
   let shown: Vec<Entry> = found.iter().skip(at * PAGE).take(PAGE).map(|entry| (*entry).clone()).collect();
   let words = format!("Page {} of {pages}, {} entries", at + 1, found.len());
   state.view.page = at;
   let list = Node::create(DIALOG, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   if shown.is_empty() {
      list.insert(&Node::create(DIALOG, &label("Nothing logged here yet.".to_owned(), TextStyle::Muted))?, None);
   }
   for (index, entry) in shown.iter().enumerate() {
      if index > 0 {
         list.insert(&Node::create(DIALOG, &Component::Divider)?, None);
      }
      list.insert(&row(index, entry, options, &state.people)?, None);
   }
   Ok((list, shown, words))
}

fn redraw() {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      if state.open.is_none() {
         return;
      }
      let view = &state.view;
      if state.log.read(view.filter, view.guild) {
         state.badge();
         state.save_turn += 1;
         defer(SAVE, state.save_turn);
      }
      match page(state, &options) {
         Ok((list, shown, words)) => {
            if let Some(open) = &mut state.open {
               open.scroll.remove(&open.list);
               open.scroll.insert(&list, None);
               open.list = list;
               open.shown = shown;
               let _ = open.pages.update(&label(words, TextStyle::Muted));
            }
         },
         Err(err) => write(Level::Warn, &format!("could not redraw the log: {}", err.name())),
      }
   });
}

fn filter_select(selected: Filter) -> Result<Node, UiError> {
   Node::create_select(PICK_FILTER, &Select {
      entries:  FILTERS
         .iter()
         .map(|filter| SelectEntry { value: filter.value().to_owned(), label: filter.label().to_owned() })
         .collect(),
      selected: Some(selected.value().to_owned()),
   })
}

fn server_select(state: &State) -> Result<Node, UiError> {
   let mut entries = vec![SelectEntry { value: ALL_SERVERS.to_owned(), label: "All servers".to_owned() }];
   for (guild, name) in state.log.servers() {
      let name = if name.is_empty() { state.servers.get(&guild).cloned().unwrap_or_else(|| guild.to_string()) } else { name };
      entries.push(SelectEntry { value: guild.to_string(), label: name });
   }
   let selected = state.view.guild.map_or_else(|| ALL_SERVERS.to_owned(), |guild| guild.to_string());
   Node::create_select(PICK_SERVER, &Select { entries, selected: Some(selected) })
}

fn open() -> Result<(), UiError> {
   let options = Options::load();
   STATE.with_borrow_mut(|state| -> Result<(), UiError> {
      state.open = None;
      state.view.page = 0;
      let root = Node::create(DIALOG, &Component::Column(stack(Space::Md, Align::Stretch)))?;
      let tools = Node::create(DIALOG, &Component::Row(stack(Space::Sm, Align::Center)))?;
      tools.insert(&filter_select(state.view.filter)?, None);
      tools.insert(&server_select(state)?, None);
      tools.insert(
         &Node::create(SEARCH, &Component::Input(Input {
            initial:     state.view.query.clone(),
            placeholder: "Search names, text, channels or ids".to_owned(),
            style:       InputStyle::Search,
            multiline:   false,
         }))?,
         None,
      );
      root.insert(&tools, None);
      let scroll = Node::create(DIALOG, &Component::Scroll(Scroll { max_height: Some(560), columns: 1 }))?;
      if state.log.read(state.view.filter, state.view.guild) {
         state.badge();
         state.save_turn += 1;
         defer(SAVE, state.save_turn);
      }
      let (list, shown, words) = page(state, &options)?;
      scroll.insert(&list, None);
      root.insert(&scroll, None);
      let footer = Node::create(DIALOG, &Component::Row(stack(Space::Sm, Align::Center)))?;
      footer.insert(&button(BACK, "Newer", ButtonStyle::Secondary, false)?, None);
      let pages = Node::create(DIALOG, &label(words, TextStyle::Muted))?;
      footer.insert(&pages, None);
      footer.insert(&button(NEXT, "Older", ButtonStyle::Secondary, false)?, None);
      footer.insert(&button(EXPORT, "Save as text", ButtonStyle::Secondary, false)?, None);
      footer.insert(&button(CLEAR, "Clear shown", ButtonStyle::Danger, false)?, None);
      let dialog = Dialog {
         title:    "Event Logs".to_owned(),
         subtitle: Some(format!("{} entries kept", state.log.entries.len())),
         size:     DialogSize::Large,
      };
      let mounted = open_dialog(&dialog, &root, Some(&footer))?;
      state.open = Some(Open { scroll, list, pages, shown, _dialog: mounted });
      Ok(())
   })
}

fn open_or_say() {
   if let Err(err) = open() {
      toast(&format!("Event Logs: {}", err.name()));
   }
}

fn shortcut(text: &str) {
   let parsed = parse_shortcut(text);
   let mounted = parsed.and_then(|shortcut| match add_shortcut(SHORTCUT, &shortcut) {
      Ok(mounted) => Some(mounted),
      Err(err) => {
         toast(&format!("Event Logs shortcut: {}", err.name()));
         None
      },
   });
   if !text.trim().is_empty() && parse_shortcut(text).is_none() {
      toast("Event Logs: a shortcut needs Ctrl or Alt and one key, like Ctrl+Shift+E");
   }
   STATE.with_borrow_mut(|state| state.shortcut = mounted);
}

fn parse_shortcut(text: &str) -> Option<Shortcut> {
   let (mut ctrl, mut shift, mut alt, mut key) = (false, false, false, None);
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" => ctrl = true,
         "shift" => shift = true,
         "alt" => alt = true,
         _ if key.is_none() => key = Some(part.to_owned()),
         _ => return None,
      }
   }
   if !(ctrl || alt) {
      return None;
   }
   Some(Shortcut { key: key?, ctrl, shift, alt })
}

async fn export() {
   let lines: Vec<String> = STATE.with_borrow(|state| {
      let view = &state.view;
      state
         .log
         .view(view.filter, view.guild, &view.query)
         .iter()
         .map(|entry| entry.line(local_offset(entry.at).unwrap_or(0)))
         .collect()
   });
   if lines.is_empty() {
      toast("Event Logs: nothing to save");
      return;
   }
   let at = now();
   let name = format!("event_logs_{}.txt", logic::date(at, local_offset(at).unwrap_or(0)));
   match save_file(name.clone(), lines.join("\n").into_bytes()).await {
      Ok(true) => toast(&format!("Saved {name}")),
      Ok(false) => {},
      Err(err) => toast(&format!("Event Logs: could not save, {}", err.name())),
   }
}

async fn actions(index: usize) {
   let Some(entry) = STATE.with_borrow(|state| state.open.as_ref().and_then(|open| open.shown.get(index).cloned())) else {
      return;
   };
   let mut rows: Vec<(&str, String)> = Vec::new();
   if let Some(channel) = entry.channel {
      let go = if entry.message.is_some() && entry.kind != LogKind::Delete { "Go to message" } else { "Go to channel" };
      rows.push((go, channel.to_string()));
   }
   if entry.user != 0 {
      rows.push(("Copy user ID", entry.user.to_string()));
   }
   if !entry.name.is_empty() {
      rows.push(("Copy name", entry.name.clone()));
   }
   if let Some(channel) = entry.channel {
      rows.push(("Copy channel ID", channel.to_string()));
   }
   if let Some(message) = entry.message {
      rows.push(("Copy message ID", message.to_string()));
   }
   rows.push(("Copy this line", entry.line(local_offset(entry.at).unwrap_or(0))));
   let choices = rows
      .iter()
      .map(|(words, _)| Choice { label: (*words).to_owned(), icon: None, danger: false })
      .collect();
   let Some(picked) = choose(Some(entry.kind.label().to_owned()), None, choices).await else {
      return;
   };
   let Some((words, value)) = rows.get(picked as usize) else {
      return;
   };
   if words.starts_with("Go to") {
      let Ok(channel) = value.parse::<u64>() else {
         return;
      };
      let message = entry.message.filter(|_| entry.kind != LogKind::Delete);
      if let Err(err) = navigate(entry.guild, channel, message) {
         toast(&format!("Event Logs: {}", err.name()));
      }
   } else {
      copy(value);
      toast("Copied");
   }
}

struct EventLogs;

#[sunbird_sdk::plugin(
   enabled: false,
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Logs pings, edited and deleted messages, voice, friend and server changes in one \
                 searchable list.",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for EventLogs {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let all = || GatewayFilter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::with_capacity(EVENTS.len() + 11);
      for (index, event) in EVENTS.into_iter().enumerate() {
         hooks.push(subscribe(index as u32, event, all()).map_err(gateway)?);
      }
      for (tag, event) in [
         (MESSAGE_NEW, Event::MessageCreate.name()),
         (MESSAGE_EDIT, Event::MessageUpdate.name()),
         (MESSAGE_GONE, Event::MessageDelete.name()),
         (MESSAGES_GONE, Event::MessageDeleteBulk.name()),
         (FRIEND, Event::RelationshipAdd.name()),
         (FRIEND_GONE, Event::RelationshipRemove.name()),
         (MEMBER_EDIT, Event::GuildMemberUpdate.name()),
      ] {
         hooks.push(subscribe(tag, event, all()).map_err(gateway)?);
      }
      // Discord sends these to people only now and then; builds without them log the rest.
      for (tag, event) in [
         (MEMBER_NEW, "GUILD_MEMBER_ADD"),
         (MEMBER_GONE, "GUILD_MEMBER_REMOVE"),
         (BAN, "GUILD_BAN_ADD"),
         (UNBAN, "GUILD_BAN_REMOVE"),
      ] {
         match subscribe(tag, event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("{event}: {}", err.name())),
         }
      }
      let mut log = load();
      log.trim(options.max());
      STATE.with_borrow_mut(|state| {
         state.log = log;
         state.hooks = hooks;
         state.header(options.header_button);
      });
      shortcut(&options.shortcut);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Shortcut => shortcut(&settings.shortcut),
         OptionsKey::MaxLogs => {
            STATE.with_borrow_mut(|state| state.log.trim(settings.max()));
            save();
            redraw();
         },
         OptionsKey::HeaderButton => STATE.with_borrow_mut(|state| state.header(settings.header_button)),
         OptionsKey::ShowAvatars | OptionsKey::Clock24 => redraw(),
         _ => {},
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      STATE.with_borrow_mut(|state| match tag {
         MESSAGE_NEW => state.message_new(&json, &options),
         MESSAGE_EDIT => state.message_edit(&json, &options),
         MESSAGE_GONE => {
            if options.messages
               && let (Some(message), Some(channel)) = (id(&json, "id"), id(&json, "channel_id"))
            {
               state.message_gone(message, channel, id(&json, "guild_id"), &options);
            }
         },
         MESSAGES_GONE => {
            if options.messages
               && let Some(channel) = id(&json, "channel_id")
            {
               let guild = id(&json, "guild_id");
               for message in items(&json, "ids") {
                  if let Some(message) = message.text().and_then(|text| text.parse().ok()) {
                     state.message_gone(message, channel, guild, &options);
                  }
               }
            }
         },
         FRIEND => state.friend(&json, false, &options),
         FRIEND_GONE => state.friend(&json, true, &options),
         MEMBER_NEW => state.member(&json, LogKind::MemberJoin, "Joined the server", &options),
         MEMBER_GONE => state.member(&json, LogKind::MemberLeave, "Left or was kicked", &options),
         BAN => state.member(&json, LogKind::Ban, "Banned", &options),
         UNBAN => state.member(&json, LogKind::Unban, "Unbanned", &options),
         MEMBER_EDIT => state.member_edit(&json, &options),
         index if (index as usize) < EVENTS.len() => {
            state.learn(index as usize, &json);
            state.voice(index as usize, &json, &options);
         },
         _ => {},
      });
   }

   async fn deferred(tag: u32, turn: u64) {
      match tag {
         SAVE => {
            sleep(SAVE_DELAY_MS).await;
            if STATE.with_borrow(|state| state.save_turn == turn) {
               save();
            }
         },
         SEARCHED => {
            sleep(SEARCH_DELAY_MS).await;
            if STATE.with_borrow(|state| state.search_turn == turn) {
               redraw();
            }
         },
         REDRAW => {
            sleep(REDRAW_DELAY_MS).await;
            if STATE.with_borrow(|state| state.redraw_turn == turn) {
               redraw();
            }
         },
         _ => {},
      }
   }

   async fn place_changed(place: Place) {
      let Some(channel) = place.channel else {
         return;
      };
      let changed = STATE.with_borrow_mut(|state| {
         let changed = state.log.read_channel(channel);
         if changed {
            state.badge();
            state.save_turn += 1;
            defer(SAVE, state.save_turn);
         }
         changed
      });
      if changed {
         redraw();
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (HEADER | SHORTCUT, UiEvent::Press) => open_or_say(),
         (DIALOG, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         (PICK_FILTER, UiEvent::Input(value)) => {
            STATE.with_borrow_mut(|state| {
               state.view.filter = Filter::from_value(&value).unwrap_or(Filter::All);
               state.view.page = 0;
            });
            redraw();
         },
         (PICK_SERVER, UiEvent::Input(value)) => {
            STATE.with_borrow_mut(|state| {
               state.view.guild = value.parse().ok();
               state.view.page = 0;
            });
            redraw();
         },
         (SEARCH, UiEvent::Input(value) | UiEvent::Submit(value)) => {
            STATE.with_borrow_mut(|state| {
               state.view.query = value;
               state.view.page = 0;
               state.search_turn += 1;
               defer(SEARCHED, state.search_turn);
            });
         },
         (BACK, UiEvent::Press) => {
            STATE.with_borrow_mut(|state| state.view.page = state.view.page.saturating_sub(1));
            redraw();
         },
         (NEXT, UiEvent::Press) => {
            STATE.with_borrow_mut(|state| state.view.page += 1);
            redraw();
         },
         (EXPORT, UiEvent::Press) => export().await,
         (CLEAR, UiEvent::Press) => {
            let removed = STATE.with_borrow_mut(|state| {
               let removed = state.log.clear(state.view.filter, state.view.guild);
               state.badge();
               removed
            });
            save();
            redraw();
            toast(&format!("Event Logs: cleared {removed}"));
         },
         (tag, UiEvent::Press) if (ROW..ROW + PAGE as u32).contains(&tag) => actions((tag - ROW) as usize).await,
         _ => {},
      }
   }
}
