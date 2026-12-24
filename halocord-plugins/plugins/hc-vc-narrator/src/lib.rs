//! VC Narrator: says who joins, leaves and moves in your voice channel.
//!
//! Ported from Vencord's VcNarrator. Voice changes come from the gateway;
//! names come from the client cache; speech goes through the host's
//! `ui.speak` (the speech hook this port added to the fork). Your own
//! mute and deafen changes are watched through the voice grant's state,
//! which replaces the original's audio-toggle events. The voice picker is
//! a plain list of the operating system's voices.

mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use logic::Kind;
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
   log::{
      Level,
      write,
   },
   settings::{
      Choice as SettingChoice,
      Kind as SettingKind,
      Select,
      Spec,
      SwitchSpec,
   },
   stores::{
      Cell as StoreCell,
      sql,
   },
   ui::{
      SpeechVoice,
      speak,
      speech_voices,
   },
   voice,
};

const CHANNEL_NAME: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.name'), \
                            json_extract(CAST(v AS TEXT), '$.type') FROM channels \
                            WHERE k LIKE ?1 LIMIT 1";
const CHANNEL_EXACT: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.name'), \
                             json_extract(CAST(v AS TEXT), '$.type') FROM channels \
                             WHERE k = ?1 LIMIT 1";
const USER_NAMES: &str = "SELECT json_extract(CAST(v AS TEXT), '$.username'), \
                          json_extract(CAST(v AS TEXT), '$.global_name') FROM users \
                          WHERE k = ?1 LIMIT 1";
const MEMBER_NICK: &str = "SELECT json_extract(CAST(v AS TEXT), '$.nick') FROM members \
                           WHERE k = ?1 LIMIT 1";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "voice",
      title = "Voice",
      description = "Which system voice speaks. The settings page lists the voices your system offers",
      default = ""
   )]
   voice:         String,
   #[setting(
      key = "volume",
      title = "Volume",
      description = "How loud the narrator is, 0 to 1",
      default = 1.0
   )]
   volume:        f64,
   #[setting(
      key = "rate",
      title = "Speed",
      description = "How fast the narrator speaks, 0.1 to 10. 1 is normal",
      default = 1.0
   )]
   rate:          f64,
   #[setting(
      key = "sayOwnName",
      title = "Say own name",
      description = "Also announce yourself joining and leaving",
      default = false
   )]
   say_own_name:  bool,
   #[setting(
      key = "latinOnly",
      title = "Latin only",
      description = "Strip non-Latin letters from names before saying them",
      default = false
   )]
   latin_only:    bool,
   #[setting(
      key = "joinMessage",
      title = "Join message",
      description = "Said when someone joins your channel",
      default = "{{USER}} joined"
   )]
   join:          String,
   #[setting(
      key = "leaveMessage",
      title = "Leave message",
      description = "Said when someone leaves your channel",
      default = "{{USER}} left"
   )]
   leave:         String,
   #[setting(
      key = "moveMessage",
      title = "Move message",
      description = "Said when someone moves between channels",
      default = "{{USER}} moved to {{CHANNEL}}"
   )]
   move_message:  String,
   #[setting(
      key = "muteMessage",
      title = "Mute message",
      description = "Said when you mute yourself",
      default = "{{USER}} muted"
   )]
   mute:          String,
   #[setting(
      key = "unmuteMessage",
      title = "Unmute message",
      description = "Said when you unmute yourself",
      default = "{{USER}} unmuted"
   )]
   unmute:        String,
   #[setting(
      key = "deafenMessage",
      title = "Deafen message",
      description = "Said when you deafen yourself",
      default = "{{USER}} deafened"
   )]
   deafen:        String,
   #[setting(
      key = "undeafenMessage",
      title = "Undeafen message",
      description = "Said when you undeafen yourself",
      default = "{{USER}} undeafened"
   )]
   undeafen:      String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Voice,
   Watch,
}

#[derive(Default)]
struct State {
   seats:    HashMap<u64, u64>,
   my_last:  Option<u64>,
   names:    HashMap<u64, (String, String)>,
   channels: HashMap<u64, (String, u32, Option<u64>)>,
   nicks:    HashMap<(u64, u64), String>,
   /// (self mute, self deaf) as last seen; None until first read.
   own:      Option<(bool, bool)>,
   subs:     Vec<Subscription>,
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

fn template<'a>(options: &'a Options, key: &str) -> &'a str {
   match key {
      "joinMessage" => &options.join,
      "leaveMessage" => &options.leave,
      "moveMessage" => &options.move_message,
      "muteMessage" => &options.mute,
      "unmuteMessage" => &options.unmute,
      "deafenMessage" => &options.deafen,
      _ => &options.undeafen,
   }
}

fn say(text: &str) {
   if text.trim().is_empty() {
      return;
   }
   let options = Options::load();
   let voice_name = (!options.voice.is_empty()).then_some(options.voice.as_str());
   if let Err(err) = speak(text, voice_name, logic::percent(options.volume), logic::rate(options.rate)) {
      write(Level::Warn, &format!("VC Narrator: could not speak ({})", err.name()));
   }
}

async fn user_names(user: u64) -> (String, String) {
   if let Some(names) = STATE.with_borrow(|state| state.names.get(&user).cloned()) {
      return names;
   }
   let found = sql(USER_NAMES.to_owned(), vec![padded(user)]).await;
   let names = found.map_or_else(
      |_| (String::new(), String::new()),
      |rows| {
         let row = rows.rows.first();
         (
            row.and_then(|row| cell_text(row.first())).unwrap_or_default(),
            row.and_then(|row| cell_text(row.get(1))).unwrap_or_default(),
         )
      },
   );
   STATE.with_borrow_mut(|state| {
      state.names.insert(user, names.clone());
   });
   names
}

/// (name, type, guild) for a channel, from the client cache.
async fn channel_info(channel: u64) -> (String, u32, Option<u64>) {
   if let Some(info) = STATE.with_borrow(|state| state.channels.get(&channel).cloned()) {
      return info;
   }
   let like = format!("%:{}", padded(channel));
   let found = sql(CHANNEL_NAME.to_owned(), vec![like]).await;
   let mut rows = found.ok().map(|rows| rows.rows).unwrap_or_default();
   if rows.is_empty()
      && let Ok(exact) = sql(CHANNEL_EXACT.to_owned(), vec![padded(channel)]).await
   {
      rows = exact.rows;
   }
   let info = rows.first().map_or_else(
      || (String::new(), 0, None),
      |row| {
         let key = cell_text(row.first()).unwrap_or_default();
         let guild = key
            .split(':')
            .next()
            .and_then(|head| head.trim_start_matches('0').parse::<u64>().ok())
            .filter(|guild| *guild != 0);
         let name = cell_text(row.get(1)).unwrap_or_default();
         let kind = cell_text(row.get(2)).and_then(|text| text.parse::<u32>().ok()).unwrap_or(0);
         (name, kind, guild)
      },
   );
   STATE.with_borrow_mut(|state| {
      state.channels.insert(channel, info.clone());
   });
   info
}

async fn nick(guild: Option<u64>, user: u64) -> String {
   let Some(guild) = guild else {
      return String::new();
   };
   if let Some(nick) = STATE.with_borrow(|state| state.nicks.get(&(guild, user)).cloned()) {
      return nick;
   }
   let key = format!("{}:{}", padded(guild), padded(user));
   let found = sql(MEMBER_NICK.to_owned(), vec![key]).await;
   let nick = found
      .ok()
      .and_then(|rows| rows.rows.first().and_then(|row| cell_text(row.first())))
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      state.nicks.insert((guild, user), nick.clone());
   });
   nick
}

/// Speaks the template for `key` about `user` in `channel` (None channel is
/// left for templates without one).
async fn announce(key: &str, user: Option<u64>, channel: Option<u64>) {
   let options = Options::load();
   let (username, global) = match user {
      Some(user) => user_names(user).await,
      None => (String::new(), String::new()),
   };
   let (channel_name, _kind, guild) = match channel {
      Some(channel) => channel_info(channel).await,
      None => (String::new(), 0, None),
   };
   let nickname = match user {
      Some(user) => nick(guild, user).await,
      None => String::new(),
   };
   let display = if global.is_empty() { username.clone() } else { global };
   let nickname = if nickname.is_empty() { display.clone() } else { nickname };
   let text = logic::format_text(
      template(&options, key),
      &username,
      &channel_name,
      &display,
      &nickname,
      options.latin_only,
   );
   say(&text);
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

/// Puts the settings page up with the voices this system offers in the picker.
fn define_page(voices: Vec<SpeechVoice>) {
   let stored = Options::load().voice;
   let mut choices = vec![SettingChoice {
      value: String::new(),
      label: "System default".to_owned(),
   }];
   for voice in &voices {
      let label = if voice.lang.is_empty() {
         voice.name.clone()
      } else {
         format!("{} ({})", voice.name, voice.lang)
      };
      choices.push(SettingChoice {
         value: voice.id.clone(),
         label,
      });
   }
   let voice_default = if choices.iter().any(|choice| choice.value == stored) {
      stored
   } else {
      String::new()
   };
   let mut specs = vec![
      Spec {
         key: "voice".to_owned(),
         title: "Voice".to_owned(),
         description: Some(
            "Which system voice speaks. System default follows your computer's speech settings"
               .to_owned(),
         ),
         kind: SettingKind::Select(Select {
            options: choices,
            default: voice_default,
         }),
      },
      number("volume", "Volume", "How loud the narrator is, 0 to 1", 1.0),
      number("rate", "Speed", "How fast the narrator speaks, 0.1 to 10. 1 is normal", 1.0),
      switch("sayOwnName", "Say own name", "Also announce yourself joining and leaving", false),
      switch(
         "latinOnly",
         "Latin only",
         "Strip non-Latin letters from names before saying them",
         false,
      ),
      text("joinMessage", "Join message", "Said when someone joins your channel", "{{USER}} joined"),
      text("leaveMessage", "Leave message", "Said when someone leaves your channel", "{{USER}} left"),
      text(
         "moveMessage",
         "Move message",
         "Said when someone moves between channels",
         "{{USER}} moved to {{CHANNEL}}",
      ),
      text("muteMessage", "Mute message", "Said when you mute yourself", "{{USER}} muted"),
      text("unmuteMessage", "Unmute message", "Said when you unmute yourself", "{{USER}} unmuted"),
      text("deafenMessage", "Deafen message", "Said when you deafen yourself", "{{USER}} deafened"),
      text(
         "undeafenMessage",
         "Undeafen message",
         "Said when you undeafen yourself",
         "{{USER}} undeafened",
      ),
   ];
   for (key, title) in [
      ("testJoin", "Test the join message"),
      ("testLeave", "Test the leave message"),
      ("testMove", "Test the move message"),
      ("testMute", "Test the mute message"),
      ("testUnmute", "Test the unmute message"),
      ("testDeafen", "Test the deafen message"),
      ("testUndeafen", "Test the undeafen message"),
   ] {
      specs.push(Spec {
         key: key.to_owned(),
         title: title.to_owned(),
         description: Some("Speak it now, with your own name in it".to_owned()),
         kind: SettingKind::Button(None),
      });
   }
   sunbird::plugin::settings::define(&specs);
}

/// A test button pressed: speaks that template with the signed-in user's own
/// names, as the original's preview buttons do.
async fn test_say(key: &str) {
   let template_key = match key {
      "testJoin" => "joinMessage",
      "testLeave" => "leaveMessage",
      "testMove" => "moveMessage",
      "testMute" => "muteMessage",
      "testUnmute" => "unmuteMessage",
      "testDeafen" => "deafenMessage",
      _ => "undeafenMessage",
   };
   let me = current_user();
   let guild = voice::state().await.ok().and_then(|state| state.guild);
   let (username, global) = match me {
      Some(me) => user_names(me).await,
      None => (String::new(), String::new()),
   };
   let nickname = match me {
      Some(me) => nick(guild, me).await,
      None => String::new(),
   };
   let options = Options::load();
   let display = if global.is_empty() { username.clone() } else { global };
   let nickname = if nickname.is_empty() { display.clone() } else { nickname };
   say(&logic::format_text(
      template(&options, template_key),
      &username,
      "general",
      &display,
      &nickname,
      options.latin_only,
   ));
}

struct VcNarrator;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, voice],
   description: "Announces when users join, leave, or move voice channels, and your own mute changes",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for VcNarrator {
   async fn init() -> Result<(), String> {
      let voices = match speech_voices() {
         Ok(voices) => voices,
         Err(err) => {
            write(
               Level::Warn,
               &format!("VC Narrator: no speech voices found ({})", err.name()),
            );
            Vec::new()
         },
      };
      define_page(voices);
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subs = vec![
         subscribe(Hook::Voice.into(), "VOICE_STATE_UPDATE", all).map_err(|err| format!("{err:?}"))?,
      ];
      STATE.with_borrow_mut(|state| {
         state.subs = subs;
      });
      let generation = GENERATION.get() + 1;
      GENERATION.set(generation);
      defer(Hook::Watch.into(), generation);
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key.starts_with("test") {
         test_say(&key).await;
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag != Hook::Voice {
         return;
      }
      let json = payload.json();
      let Some(user) = json.get("user_id").and_then(|id| id.unsigned()) else {
         return;
      };
      let channel = json.get("channel_id").and_then(|id| id.unsigned());
      let me = current_user();
      let is_me = Some(user) == me;
      let (previous, my_channel) = STATE.with_borrow_mut(|state| {
         let previous = state.seats.remove(&user);
         if let Some(channel) = channel {
            state.seats.insert(user, channel);
         }
         let my_channel = me.and_then(|me| state.seats.get(&me).copied()).or(state.my_last);
         (previous, my_channel)
      });
      let my_last = STATE.with_borrow(|state| state.my_last);
      let (kind, named_channel) = logic::classify(is_me, channel, previous, my_last);
      if is_me {
         STATE.with_borrow_mut(|state| {
            state.my_last = channel;
         });
      }
      if kind == Kind::Nothing {
         return;
      }
      // Other people only matter in the channel we sit in (or just left).
      if !is_me {
         if let Some(mine) = my_channel {
            if channel != Some(mine) && previous != Some(mine) {
               return;
            }
         } else {
            return;
         }
      }
      // Stage channels stay silent, as the original keeps them.
      if let Some(named) = named_channel {
         let (_name, channel_type, _guild) = channel_info(named).await;
         if channel_type == 13 {
            return;
         }
      }
      let name_for = Options::load()
         .say_own_name
         .then_some(user)
         .or_else(|| (!is_me).then_some(user));
      announce(kind.key(), name_for, named_channel).await;
   }

   async fn deferred(tag: Hook, generation: u64) {
      if tag != Hook::Watch {
         return;
      }
      loop {
         sleep(1_000).await;
         if GENERATION.get() != generation {
            return;
         }
         let Ok(state) = voice::state().await else {
            continue;
         };
         if state.channel.is_some() {
            STATE.with_borrow_mut(|held| {
               held.my_last = state.channel;
            });
         }
         let now = (state.self_mute, state.self_deaf);
         let before = STATE.with_borrow(|held| held.own);
         STATE.with_borrow_mut(|held| held.own = Some(now));
         let Some((was_mute, was_deaf)) = before else {
            continue;
         };
         if now.0 != was_mute {
            announce(if now.0 { "muteMessage" } else { "unmuteMessage" }, None, state.channel).await;
         }
         if now.1 != was_deaf {
            announce(if now.1 { "deafenMessage" } else { "undeafenMessage" }, None, state.channel).await;
         }
      }
   }
}
