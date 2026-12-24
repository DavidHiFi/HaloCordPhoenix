mod logic;
mod tracker;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Activities,
   Emoji,
   Entry,
   Kind as LogKind,
   Logs,
   Seen,
   Wants,
};
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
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
   http::{
      FetchError,
      Method,
      Request,
      fetch,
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
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      add_shortcut,
      choose,
      mount,
      open_dialog,
      open_url,
      play_sound,
      save_file,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};
use tracker::{
   EVENTS,
   Moved,
   Tracker,
   id,
};

/// Where VoiceChannelLog kept its logs.
const KEY: &str = "VoiceChannelLog_logs";
/// Joins in the first seconds after you join are the people already there, not
/// arrivals.
const QUIET_MS: u64 = 5000;
const SAVE_DELAY_MS: u32 = 500;
const NAMES_MAX: usize = 5000;
const APPS_MAX: usize = 200;

/// Where soundboard sounds come from.
const SOUNDS: &str = "https://cdn.discordapp.com/soundboard-sounds/";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum SoundFile {
   #[choice(value = ".ogg", label = ".ogg")]
   Ogg,
   #[choice(value = ".mp3", label = ".mp3")]
   Mp3,
   #[choice(value = ".wav", label = ".wav")]
   Wav,
}

impl SoundFile {
   fn ending(self) -> &'static str {
      match self {
         Self::Ogg => ".ogg",
         Self::Mp3 => ".mp3",
         Self::Wav => ".wav",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "logJoinLeave",
      title = "Joins and leaves",
      description = "Log when users join, leave, or move between voice channels.",
      default = true
   )]
   join_leave:     bool,
   #[setting(
      key = "logSoundboard",
      title = "Soundboard",
      description = "Log when users play soundboard sounds.",
      default = true
   )]
   soundboard:     bool,
   #[setting(
      key = "soundboardVolume",
      title = "Soundboard volume",
      description = "How loud a soundboard sound plays from the log, from 0 to 1.",
      default = 0.5
   )]
   soundboard_volume: f64,
   #[setting(
      key = "logMuteDeafen",
      title = "Server mute and deafen",
      description = "Log when users are server muted or deafened.",
      default = true
   )]
   mute_deafen:    bool,
   #[setting(
      key = "logVideo",
      title = "Camera",
      description = "Log when users turn their camera on or off.",
      default = true
   )]
   video:          bool,
   #[setting(
      key = "logStream",
      title = "Screensharing",
      description = "Log when users start or stop screensharing.",
      default = true
   )]
   stream:         bool,
   #[setting(
      key = "logActivity",
      title = "Activities",
      description = "Log when users start embedded activities.",
      default = true
   )]
   activity:       bool,
   #[setting(
      key = "ignoreBlockedUsers",
      title = "Ignore blocked users",
      description = "Do not log blocked users.",
      default = false
   )]
   ignore_blocked: bool,
   #[setting(
      key = "headerButton",
      title = "Title bar button",
      description = "Shows a button in the title bar that opens the log of the call you are \
                     in",
      default = true
   )]
   header_button:  bool,
   #[setting(
      key = "maxEntries",
      title = "Entries per channel",
      description = "The newest entries each channel keeps (100 to 5000)",
      default = 1000.0
   )]
   max_entries:    f64,
   #[setting(
      key = "maxChannels",
      title = "Channels kept",
      description = "The channels with logs to keep, the ones used last first (1 to 1000)",
      default = 100.0
   )]
   max_channels:   f64,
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
      description = "Opens the log of the call you are in, like Ctrl+Shift+L. Empty for none",
      default = ""
   )]
   shortcut:       String,
   #[setting(
      key = "soundboardFileType",
      title = "Saved sound file type",
      description = "The file ending a saved soundboard sound gets",
      default = SoundFile::Ogg
   )]
   sound_file:     SoundFile,
}

impl Options {
   fn per_channel(&self) -> usize {
      self.max_entries.clamp(100.0, 5000.0) as usize
   }

   fn channels(&self) -> usize {
      self.max_channels.clamp(1.0, 1000.0) as usize
   }

   fn wants(&self) -> Wants {
      Wants {
         join_leave:  self.join_leave,
         mute_deafen: self.mute_deafen,
         video:       self.video,
         stream:      self.stream,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   GuildGone,
   Voice,
   Passive,
   ChannelNew,
   ChannelChanged,
   ChannelGone,
   Friend,
   FriendChanged,
   FriendGone,
   Sound,
   Activity,
   Menu,
   Shortcut,
   Dialog,
   Clear,
   Play,
   Download,
   View,
   Save,
   Header,
}

const READS: [Hook; 9] = [
   Hook::Ready,
   Hook::Supplemental,
   Hook::Guild,
   Hook::GuildGone,
   Hook::Voice,
   Hook::Passive,
   Hook::ChannelNew,
   Hook::ChannelChanged,
   Hook::ChannelGone,
];

/// Only these reads are live changes. The rest load or reload what Discord
/// already had.
const LIVE: [Hook; 2] = [Hook::Voice, Hook::Passive];

const BLOCKED: u64 = 2;

#[derive(Clone)]
struct Person {
   name:   String,
   avatar: Option<String>,
}

struct Open {
   channel: u64,
   scroll:  Node,
   list:    Node,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   tracker:    Tracker,
   logs:       Logs,
   activities: Activities,
   blocked:    HashSet<u64>,
   people:     HashMap<u64, Person>,
   apps:       HashMap<u64, String>,
   /// The voice channel you are in, as last seen.
   mine:       Option<u64>,
   call_start: Option<u64>,
   save_turn:  u64,
   hooks:      Vec<Subscription>,
   row:        Option<Action>,
   shortcut:   Option<Mounted>,
   header:     Option<(Node, Mounted)>,
   open:       Option<Open>,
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

fn seen(seat: hcs_logic::voice::Seat) -> Seen {
   Seen {
      channel: seat.channel,
      mute:    seat.mute,
      deaf:    seat.deaf,
      video:   seat.video,
      stream:  seat.stream,
   }
}

impl State {
   fn remember(&mut self, user: u64, person: Person) {
      if self.people.len() >= NAMES_MAX
         && !self.people.contains_key(&user)
         && let Some(&gone) = self.people.keys().next()
      {
         self.people.remove(&gone);
      }
      self.people.insert(user, person);
   }

   fn ready(&mut self, json: &Value) {
      self.blocked.clear();
      if let Some((me, person)) = json.get("user").and_then(|user| person(&user)) {
         self.remember(me, person);
      }
      for user in items(json, "users") {
         if let Some((user, person)) = person(&user) {
            self.remember(user, person);
         }
      }
      for row in items(json, "relationships") {
         self.relationship(&row);
      }
   }

   fn relationship(&mut self, row: &Value) {
      let Some(user) = id(row, "id").or_else(|| id(row, "user_id")) else {
         return;
      };
      if row.get("type").and_then(|kind| kind.unsigned()) == Some(BLOCKED) {
         self.blocked.insert(user);
      } else {
         self.blocked.remove(&user);
      }
      if let Some((user, person)) = row.get("user").and_then(|user| person(&user)) {
         self.remember(user, person);
      }
   }

   /// Names from the `member.user` voice states carry.
   fn names(&mut self, json: &Value) {
      let mut members: Vec<Value> = items(json, "updated_voice_states")
         .into_iter()
         .chain(items(json, "voice_states"))
         .filter_map(|state| state.get("member"))
         .collect();
      members.extend(json.get("member"));
      for member in members {
         if let Some((user, person)) = member.get("user").and_then(|user| person(&user)) {
            self.remember(user, person);
         }
      }
   }

   fn ignored(&self, user: u64, options: &Options) -> bool {
      options.ignore_blocked && self.blocked.contains(&user)
   }

   fn log(&mut self, mut entry: Entry, options: &Options) {
      if let Some(person) = self.people.get(&entry.user) {
         entry.name = person.name.clone();
         entry.avatar = person.avatar.clone();
      }
      let channel = entry.channel;
      self
         .logs
         .add(entry, options.per_channel(), options.channels());
      self.save_turn += 1;
      defer(Hook::Save.into(), self.save_turn);
      if self
         .open
         .as_ref()
         .is_some_and(|open| open.channel == channel)
      {
         self.redraw(options);
      }
   }

   /// Logs your own joins and leaves, as VoiceChannelLog read them from channel
   /// selects.
   fn you(&mut self, me: u64, at: u64, options: &Options) {
      let now_in = self.tracker.seats.find(me).map(|(_, seat)| seat.channel);
      let was_in = self.mine;
      if now_in == was_in {
         return;
      }
      self.mine = now_in;
      self.header(options.header_button);
      match (was_in, now_in) {
         (Some(old), None) => {
            if options.join_leave {
               self.log(Entry::new(LogKind::Leave, me, old, at), options);
            }
            self.call_start = None;
            self.activities.clear();
         },
         (None, Some(new)) => {
            self.call_start = Some(at);
            if options.join_leave {
               self.log(Entry::new(LogKind::Join, me, new, at), options);
            }
         },
         _ => {},
      }
   }

   fn read(&mut self, tag: Hook, index: usize, json: &Value, options: &Options) {
      self.names(json);
      if tag == Hook::Ready {
         self.ready(json);
      }
      let moves = self.tracker.read(index, json);
      let at = now();
      let Some(me) = current_user() else {
         return;
      };
      if !LIVE.contains(&tag) {
         self.you(me, at, options);
         return;
      }
      let quiet = self
         .call_start
         .is_some_and(|start| at.saturating_sub(start) < QUIET_MS);
      for Moved { user, old, new, .. } in merged(moves) {
         if user == me || self.ignored(user, options) {
            continue;
         }
         let mine = self.tracker.seats.find(me).map(|(_, seat)| seat.channel);
         let entries = logic::changes(
            user,
            at,
            old.map(seen),
            new.map(seen),
            mine,
            quiet,
            options.wants(),
         );
         for entry in entries {
            self.log(entry, options);
         }
      }
      self.you(me, at, options);
   }

   fn sound(&mut self, json: &Value, options: &Options) {
      let (Some(user), Some(channel), Some(sound)) = (
         id(json, "user_id"),
         id(json, "channel_id"),
         id(json, "sound_id"),
      ) else {
         return;
      };
      if !options.soundboard || self.mine != Some(channel) || self.ignored(user, options) {
         return;
      }
      let emoji = json
         .get("emoji")
         .filter(|emoji| emoji.kind() == Kind::Object)
         .map(|emoji| {
            Emoji {
               name:     text(&emoji, "name").unwrap_or_default(),
               id:       id(&emoji, "id"),
               animated: emoji
                  .get("animated")
                  .and_then(|value| value.boolean())
                  .unwrap_or(false),
            }
         });
      let entry = Entry {
         sound: Some(sound),
         emoji,
         ..Entry::new(LogKind::Soundboard, user, channel, now())
      };
      self.log(entry, options);
   }

   /// The header button shows only while you are in a call, like the
   /// original's.
   fn header(&mut self, on: bool) {
      if !(on && self.mine.is_some()) {
         self.header = None;
         return;
      }
      if self.header.is_some() {
         return;
      }
      let icon = Button {
         label:    "Voice Channel Logs".to_owned(),
         icon:     Some(Icon::Mana("ListView".to_owned())),
         style:    ButtonStyle::Icon,
         active:   false,
         disabled: false,
      };
      let made = Node::create(Hook::Header.into(), &Component::Button(icon)).and_then(|node| {
         let mounted = mount("title-bar", &node)
            .or_else(|_| mount(Slot::HeaderActions.name(), &node))?;
         Ok((node, mounted))
      });
      match made {
         Ok(made) => self.header = Some(made),
         Err(err) => write(Level::Warn, &format!("header button: {}", err.name())),
      }
   }

   fn redraw(&mut self, options: &Options) {
      let Some(open) = &self.open else {
         return;
      };
      match list(self.logs.get(open.channel), self.call_start, options) {
         Ok(list) => {
            open.scroll.remove(&open.list);
            open.scroll.insert(&list, None);
            if let Some(open) = &mut self.open {
               open.list = list;
            }
         },
         Err(err) => {
            write(
               Level::Warn,
               &format!("could not redraw the log: {}", err.name()),
            )
         },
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

fn load() -> Logs {
   let mut logs = Logs::default();
   let Some(saved) = storage::get(KEY).and_then(|json| Value::parse(&json)) else {
      return logs;
   };
   if saved.kind() != Kind::Object {
      return logs;
   }
   for (channel, entries) in saved.entries() {
      let Ok(channel) = channel.parse::<u64>() else {
         continue;
      };
      if entries.kind() != Kind::Array {
         continue;
      }
      let read: Vec<Entry> = entries
         .items()
         .iter()
         .filter_map(|entry| revive(entry, channel))
         .collect();
      if !read.is_empty() {
         logs.channels.insert(channel, read);
      }
   }
   logs
}

fn revive(json: &Value, channel: u64) -> Option<Entry> {
   let kind = LogKind::from_name(&text(json, "type")?)?;
   let at = json.get("timestamp")?.unsigned()?;
   let emoji = json
      .get("emoji")
      .filter(|emoji| emoji.kind() == Kind::Object)
      .map(|emoji| {
         Emoji {
            name:     text(&emoji, "name").unwrap_or_default(),
            id:       id(&emoji, "id"),
            animated: emoji
               .get("animated")
               .and_then(|value| value.boolean())
               .unwrap_or(false),
         }
      });
   Some(Entry {
      name: text(json, "name").unwrap_or_default(),
      avatar: text(json, "avatar"),
      old: id(json, "oldChannelId"),
      new: id(json, "newChannelId"),
      sound: id(json, "soundId"),
      emoji,
      enabled: json
         .get("enabled")
         .and_then(|value| value.boolean())
         .unwrap_or(false),
      activity: text(json, "activityName"),
      app: id(json, "applicationId"),
      ..Entry::new(kind, id(json, "userId")?, channel, at)
   })
}

fn save() {
   let json = STATE.with_borrow(|state| state.logs.to_json());
   if let Err(err) = storage::set(KEY, &json) {
      write(
         Level::Warn,
         &format!("could not save voice logs: {}", err.name()),
      );
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn label(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn avatar(entry: &Entry) -> String {
   match entry.avatar.as_deref() {
      Some(hash) if !hash.is_empty() => {
         let ext = if hash.starts_with("a_") { "gif" } else { "png" };
         format!(
            "https://cdn.discordapp.com/avatars/{}/{hash}.{ext}?size=64",
            entry.user
         )
      },
      _ => {
         format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (entry.user >> 22) % 6
         )
      },
   }
}

fn row(entry: &Entry, start: Option<u64>, options: &Options) -> Result<Node, UiError> {
   let tag = Hook::Dialog.into();
   let line = Node::create(tag, &Component::Row(stack(Space::Sm, Align::Center)))?;
   let offset = local_offset(entry.at).unwrap_or(0);
   let when = Node::create(tag, &Component::Column(stack(Space::None, Align::Start)))?;
   when.insert(
      &Node::create(
         tag,
         &label(
            logic::clock(entry.at, offset, options.clock24),
            TextStyle::Muted,
         ),
      )?,
      None,
   );
   if let Some(elapsed) = logic::elapsed(start, entry.at) {
      when.insert(&Node::create(tag, &label(elapsed, TextStyle::Muted))?, None);
   }
   line.insert(&when, None);
   line.insert(
      &Node::create(
         tag,
         &Component::Icon(Icon::Svg(entry.kind.svg().to_owned())),
      )?,
      None,
   );
   if options.show_avatars {
      let image = Image {
         url:    avatar(entry),
         width:  24,
         height: 24,
      };
      line.insert(&Node::create(tag, &Component::Image(image))?, None);
   }
   let words = Node::create(tag, &Component::Column(stack(Space::None, Align::Start)))?;
   let name = if entry.name.is_empty() {
      "Unknown".to_owned()
   } else {
      entry.name.clone()
   };
   words.insert(&Node::create(tag, &label(name, TextStyle::Label))?, None);
   let mut description = entry.description();
   if let Some(emoji) = entry
      .emoji
      .as_ref()
      .filter(|emoji| emoji.id.is_none() && !emoji.name.is_empty())
   {
      description = format!("{} {description}", emoji.name);
   }
   words.insert(
      &Node::create(tag, &label(description, TextStyle::Body))?,
      None,
   );
   line.insert(&words, None);
   Ok(line)
}

fn list(entries: &[Entry], start: Option<u64>, options: &Options) -> Result<Node, UiError> {
   let tag = Hook::Dialog.into();
   let list = Node::create(tag, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   if entries.is_empty() {
      list.insert(
         &Node::create(
            tag,
            &label("No logs to display.".to_owned(), TextStyle::Muted),
         )?,
         None,
      );
      return Ok(list);
   }
   let mut day = String::new();
   for entry in entries {
      let today = logic::date_label(entry.at, local_offset(entry.at).unwrap_or(0));
      if today != day {
         list.insert(&Node::create(tag, &Component::Divider)?, None);
         list.insert(
            &Node::create(tag, &label(today.clone(), TextStyle::Muted))?,
            None,
         );
         day = today;
      }
      list.insert(&row(entry, start, options)?, None);
   }
   Ok(list)
}

fn button(tag: Hook, text: &str, style: ButtonStyle) -> Result<Node, UiError> {
   let button = Button {
      label: text.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   };
   Node::create(tag.into(), &Component::Button(button))
}

fn open(channel: u64) -> Result<(), UiError> {
   let options = Options::load();
   let (title, entries, start) = STATE.with_borrow(|state| {
      let name = state
         .tracker
         .rooms
         .get(&channel)
         .map(|room| room.name.clone());
      let title = format!(
         "{} logs",
         name.unwrap_or_else(|| "Voice channel".to_owned())
      );
      (title, state.logs.get(channel).to_vec(), state.call_start)
   });
   let root = Node::create(
      Hook::Dialog.into(),
      &Component::Column(stack(Space::Md, Align::Stretch)),
   )?;
   let tools = Node::create(
      Hook::Dialog.into(),
      &Component::Row(stack(Space::Sm, Align::Center)),
   )?;
   if entries.iter().any(|entry| entry.sound.is_some()) {
      tools.insert(
         &button(Hook::Play, "Play a sound", ButtonStyle::Secondary)?,
         None,
      );
      tools.insert(
         &button(Hook::Download, "Save a sound", ButtonStyle::Secondary)?,
         None,
      );
   }
   if entries.iter().any(|entry| entry.app.is_some()) {
      tools.insert(
         &button(Hook::View, "View an activity", ButtonStyle::Secondary)?,
         None,
      );
   }
   root.insert(&tools, None);
   let scroll = Node::create(
      Hook::Dialog.into(),
      &Component::Scroll(Scroll {
         max_height: Some(560),
         columns:    1,
      }),
   )?;
   let body = list(&entries, start, &options)?;
   scroll.insert(&body, None);
   root.insert(&scroll, None);
   let footer = Node::create(
      Hook::Dialog.into(),
      &Component::Row(stack(Space::Sm, Align::End)),
   )?;
   footer.insert(
      &button(Hook::Clear, "Clear logs", ButtonStyle::Danger)?,
      None,
   );
   let dialog = Dialog {
      title,
      subtitle: None,
      size: DialogSize::Large,
   };
   let mounted = open_dialog(&dialog, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| {
      state.open = Some(Open {
         channel,
         scroll,
         list: body,
         _dialog: mounted,
      });
   });
   Ok(())
}

/// Lets you pick one of the open log's entries of a kind, newest first.
async fn pick(title: &str, wanted: fn(&Entry) -> bool) -> Option<Entry> {
   let options = Options::load();
   let found: Vec<Entry> = STATE.with_borrow(|state| {
      let channel = state.open.as_ref()?.channel;
      Some(
         state
            .logs
            .get(channel)
            .iter()
            .rev()
            .filter(|entry| wanted(entry))
            .cloned()
            .collect(),
      )
   })?;
   let choices = found
      .iter()
      .map(|entry| {
         let offset = local_offset(entry.at).unwrap_or(0);
         let what = entry.activity.clone().unwrap_or_else(|| "sound".to_owned());
         let who = if entry.name.is_empty() {
            "Unknown"
         } else {
            entry.name.as_str()
         };
         Choice {
            label:  format!(
               "{who}: {what} at {}",
               logic::clock(entry.at, offset, options.clock24)
            ),
            icon:   None,
            danger: false,
         }
      })
      .collect();
   let picked = choose(Some(title.to_owned()), None, choices).await?;
   found.into_iter().nth(picked as usize)
}

/// The activity's name, from the cache or Discord, once per app.
async fn app_name(app: u64) -> String {
   if let Some(name) = STATE.with_borrow(|state| state.apps.get(&app).cloned()) {
      return name;
   }
   let fetched = match get(format!("/applications/{app}/rpc")).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&response.body).and_then(|body| text(&body, "name"))
      },
      _ => None,
   };
   let name = fetched.unwrap_or_else(|| "Unknown activity".to_owned());
   STATE.with_borrow_mut(|state| {
      if state.apps.len() >= APPS_MAX {
         state.apps.clear();
      }
      state.apps.insert(app, name.clone());
   });
   name
}

async fn activity(json: Value) {
   let options = Options::load();
   if !options.activity {
      return;
   }
   let location = json.get("location");
   let channel = location
      .as_ref()
      .and_then(|location| id(location, "channel_id"));
   let (Some(channel), Some(app)) = (channel, id(&json, "application_id")) else {
      return;
   };
   let changed = STATE.with_borrow_mut(|state| {
      if state.mine != Some(channel) {
         return None;
      }
      let people: Vec<u64> = items(&json, "participants")
         .iter()
         .filter_map(|person| id(person, "user_id"))
         .filter(|&user| !state.ignored(user, &options))
         .collect();
      let (started, stopped) = state.activities.update(app, &people);
      (!started.is_empty() || !stopped.is_empty()).then_some((started, stopped))
   });
   let Some((started, stopped)) = changed else {
      return;
   };
   let name = app_name(app).await;
   let at = now();
   STATE.with_borrow_mut(|state| {
      let kinds = started.into_iter().map(|user| (LogKind::Activity, user));
      for (kind, user) in kinds.chain(
         stopped
            .into_iter()
            .map(|user| (LogKind::ActivityStop, user)),
      ) {
         let entry = Entry {
            activity: Some(name.clone()),
            app: Some(app),
            ..Entry::new(kind, user, channel, at)
         };
         state.log(entry, &options);
      }
   });
}

fn menu_row() -> Result<(), String> {
   let action = MessageAction {
      row:         Choice {
         label:  "View Voice Channel Logs".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let row = add_menu_action(Hook::Menu.into(), MenuTarget::Channel, &action)
      .map_err(|err| format!("channel menu: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(row));
   Ok(())
}

fn shortcut(text: &str) {
   let mounted = logic::shortcut(text).and_then(|(key, ctrl, shift, alt)| {
      match add_shortcut(Hook::Shortcut.into(), &Shortcut {
         key,
         ctrl,
         shift,
         alt,
      }) {
         Ok(mounted) => Some(mounted),
         Err(err) => {
            toast(&format!("Voice Channel Logs shortcut: {}", err.name()));
            None
         },
      }
   });
   if mounted.is_none() && !text.trim().is_empty() && logic::shortcut(text).is_none() {
      toast("Voice Channel Logs: a shortcut needs Ctrl or Alt and one key, like Ctrl+Shift+L");
   }
   STATE.with_borrow_mut(|state| state.shortcut = mounted);
}

fn open_or_say(channel: u64) {
   if let Err(err) = open(channel) {
      toast(&format!("Voice Channel Logs: {}", err.name()));
   }
}

struct VoiceChannelLog;

/// Fetches a soundboard sound, or says why it could not.
async fn sound_bytes(sound: u64) -> Option<Vec<u8>> {
   let request = Request {
      method:  Method::Get,
      url:     format!("{SOUNDS}{sound}"),
      headers: Vec::new(),
      body:    None,
   };
   let why = match fetch(request).await {
      Ok(response) if (200..300).contains(&response.status) => return Some(response.body),
      Ok(response) => format!("Discord said {}", response.status),
      Err(FetchError::TooLarge) => "it is too big".to_owned(),
      Err(FetchError::Timeout) => "it timed out".to_owned(),
      Err(FetchError::BadUrl) => "bad link".to_owned(),
      Err(FetchError::Network(why)) => why,
   };
   toast(&format!("Voice Channel Logs: could not get the sound, {why}"));
   None
}

/// Plays a soundboard sound in Discord, or in the browser on a Discord that cannot play it.
async fn play(sound: u64) {
   let Some(bytes) = sound_bytes(sound).await else { return };
   let volume = logic::percent(Options::load().soundboard_volume);
   if play_sound(Some(&bytes), volume).is_err()
      && let Err(err) = open_url(&format!("{SOUNDS}{sound}"))
   {
      toast(&format!("Voice Channel Logs: {}", err.name()));
   }
}

/// Fetches a soundboard sound and saves it under its id, like the original.
async fn download(sound: u64) {
   let Some(bytes) = sound_bytes(sound).await else { return };
   let name = format!("{sound}{}", Options::load().sound_file.ending());
   match save_file(name.to_owned(), bytes).await {
      Ok(true) => toast(&format!("Saved {name}")),
      Ok(false) => {},
      Err(err) => {
         toast(&format!(
            "Voice Channel Logs: could not save, {}",
            err.name()
         ))
      },
   }
}

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, http],
   description: "Logs voice channel activity including joins, leaves, soundboard, mute, camera, \
                 screenshare, and more.",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceChannelLog {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::with_capacity(EVENTS.len() + 5);
      for (hook, event) in READS.into_iter().zip(EVENTS) {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      for (hook, event) in [
         (Hook::Friend, Event::RelationshipAdd.name()),
         (Hook::FriendChanged, Event::RelationshipUpdate.name()),
         (Hook::FriendGone, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      // Builds without these dispatches still log everything else.
      for (hook, event) in [
         (Hook::Sound, "VOICE_CHANNEL_EFFECT_SEND"),
         (Hook::Activity, "EMBEDDED_ACTIVITY_UPDATE_V2"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("{event}: {}", err.name())),
         }
      }
      let mut logs = load();
      logs.trim(options.per_channel(), options.channels());
      STATE.with_borrow_mut(|state| {
         state.logs = logs;
         state.hooks = hooks;
      });
      shortcut(&options.shortcut);
      menu_row()
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Shortcut => shortcut(&settings.shortcut),
         OptionsKey::MaxEntries | OptionsKey::MaxChannels => {
            STATE.with_borrow_mut(|state| {
               state.logs.trim(settings.per_channel(), settings.channels());
               state.redraw(&settings);
            });
            save();
         },
         OptionsKey::HeaderButton => {
            STATE.with_borrow_mut(|state| state.header(settings.header_button));
         },
         OptionsKey::ShowAvatars | OptionsKey::Clock24 => {
            STATE.with_borrow_mut(|state| state.redraw(&settings));
         },
         _ => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      match tag {
         Hook::Friend | Hook::FriendChanged => {
            STATE.with_borrow_mut(|state| state.relationship(&json));
         },
         Hook::FriendGone => {
            STATE.with_borrow_mut(|state| {
               if let Some(user) = id(&json, "id") {
                  state.blocked.remove(&user);
               }
            })
         },
         Hook::Sound => STATE.with_borrow_mut(|state| state.sound(&json, &options)),
         Hook::Activity => activity(json).await,
         _ => {
            if let Some(index) = READS.iter().position(|&read| read == tag) {
               STATE.with_borrow_mut(|state| state.read(tag, index, &json, &options));
            }
         },
      }
   }

   async fn deferred(tag: Hook, turn: u64) {
      if tag != Hook::Save {
         return;
      }
      sleep(SAVE_DELAY_MS).await;
      if STATE.with_borrow(|state| state.save_turn == turn) {
         save();
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Shortcut | Hook::Header, UiEvent::Press) => {
            match STATE.with_borrow(|state| state.mine) {
               Some(channel) => open_or_say(channel),
               None => toast("You are not in a voice channel"),
            }
         },
         (Hook::Dialog, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         (Hook::Clear, UiEvent::Press) => {
            let options = Options::load();
            STATE.with_borrow_mut(|state| {
               if let Some(channel) = state.open.as_ref().map(|open| open.channel) {
                  state.logs.clear(channel);
                  state.redraw(&options);
               }
            });
            save();
         },
         (Hook::Play, UiEvent::Press) => {
            if let Some(sound) = pick("Play a sound", |entry| entry.sound.is_some())
               .await
               .and_then(|entry| entry.sound)
            {
               play(sound).await;
            }
         },
         (Hook::Download, UiEvent::Press) => {
            if let Some(sound) = pick("Save a sound", |entry| entry.sound.is_some())
               .await
               .and_then(|entry| entry.sound)
            {
               download(sound).await;
            }
         },
         (Hook::View, UiEvent::Press) => {
            if let Some(app) = pick("View an activity", |entry| entry.app.is_some())
               .await
               .and_then(|entry| entry.app)
               && let Err(err) =
                  open_url(&format!("https://discord.com/application-directory/{app}"))
            {
               toast(&format!("Voice Channel Logs: {}", err.name()));
            }
         },
         _ => {},
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, channel: u64) -> bool {
      STATE.with_borrow(|state| {
         state.tracker.rooms.contains_key(&channel) || !state.logs.get(channel).is_empty()
      })
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, channel: u64) {
      open_or_say(channel);
   }
}
