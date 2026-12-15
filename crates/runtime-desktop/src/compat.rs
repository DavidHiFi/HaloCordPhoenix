//! Discord 2.0.101321 removed libdiscord's command layer, which plugins ran
//! as `command(name, args)`. Plugins built against that interface still load,
//! and the commands Sunbird can answer another way are answered here, in the
//! command's own reply shape (`{"ok": ..}`); the rest fail with why.
//!
//! - `voice_state` comes from the gateway ([`phoenix_runtime::voice_self`]).
//! - `toggle_self_mute`, `toggle_self_deaf` and `set_self_mute_deaf` press
//!   Discord's own Toggle Mute and Toggle Deafen keybinds. Discord registers
//!   each keybind the user set as a global shortcut with the desktop portal,
//!   so on Hyprland `hyprctl dispatch global <app>:<id>` runs it even while
//!   the window is hidden. The user sets them once in Discord's Keybinds
//!   settings (any keys); without them these fail and say so.
//! - `set_app_visible` has nothing left to do where the hidden-video patch
//!   keeps video running.
//! - `join_voice` and `join_call` run Discord's own join on its UI thread
//!   ([`crate::voice_join::join`]); `watch_stream` runs Discord's own Watch
//!   there the same way, for a stream in the account's own call.
//! - `get_local_presence` is the presence the account last sent
//!   ([`phoenix_runtime::own_presence`]); `publish_presence` shows the
//!   application activity in it once through Discord's local RPC socket and
//!   takes it down again, which has Discord send the presence twice.
//! - Local volume and mute, the language and the game activity switch are
//!   Discord's synced settings ([`settings`]); the Studio input profile is
//!   Sunbird's voice filter switches; the input mode is read from Discord's
//!   device preferences.
//! - The server list, unread channels, server mutes, friends and server
//!   emoji come from the cache ([`cache`]); `ack_guilds` is the server
//!   menu's own Mark As Read.
//! - `open_dm` and `auth_sessions_view` go to Discord's API ([`rest`]).

mod cache;
mod rest;
mod settings;

use std::{
   process::{
      Command,
      Stdio,
   },
   sync::{
      Mutex,
      TryLockError,
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_runtime::{
   discord::DiscordError,
   voice_self,
};

/// The portal app id Discord registers its keybinds under.
const APP: &str = "com.discord.libdiscord";
/// How long a toggle may take in all, when its caller set no shorter wait.
const TOGGLED: Duration = Duration::from_secs(2);

/// Held for a whole toggle (read the state, press, see the change), so two
/// requests for the same state never press twice.
static PRESSING: Mutex<()> = Mutex::new(());

/// The commands answered here, for `hello`.
const ANSWERED: &[&str] = &[
   "hello",
   "voice_state",
   "voice_participants",
   "toggle_self_mute",
   "toggle_self_deaf",
   "set_self_mute_deaf",
   "leave_voice",
   "start_stream",
   "stop_stream",
   "start_camera",
   "stop_camera",
   "select_channel",
   "jump_to_message",
   "select_home",
   "set_main_window_visible",
   "set_app_visible",
   "join_voice",
   "join_call",
   "watch_stream",
   "get_local_presence",
   "publish_presence",
   "local_volume",
   "set_local_volume",
   "local_mute",
   "set_local_mute",
   "voice_input_profile",
   "set_voice_input_profile",
   "voice_input_mode",
   "open_dm",
   "auth_sessions_view",
   "guild_emojis",
   "list_guilds",
   "list_unread_channels",
   "ack_guilds",
   "guild_mute_settings",
   "get_locale",
   "get_settings",
   "set_setting",
   "list_relationships",
];

/// How long a join may take to show in the account's voice state.
const JOINED: Duration = Duration::from_secs(5);
/// How long a watch may take to send the account's own Stream Watch.
const WATCHED: Duration = Duration::from_secs(5);
/// How long an activity `publish_presence` shows stays up.
const SHOWN: Duration = Duration::from_millis(1500);

/// How long Discord's single-instance hand-off may take.
const HANDED_OFF: Duration = Duration::from_secs(5);

/// Runs `name` with `request` (`{"type": name, ...args}`) as the account in
/// front, or as the signed-in `account` when given, and never as another.
pub fn run(account: Option<&str>, name: &str, request: &str) -> Result<String, DiscordError> {
   let failed = |message: &str| {
      DiscordError::Command {
         name:    name.to_owned(),
         message: message.to_owned(),
      }
   };
   let user = match account {
      Some(account) => {
         let id = account.parse::<u64>().map_err(|_| failed("bad account id"))?;
         // Only a login Discord still holds: a signed-out account answers nothing.
         if crate::clients::signed_in_credentials_of(account).is_empty() {
            return Err(failed("that account is not signed in here"));
         }
         Some(id)
      },
      None => None,
   };
   let deadline = Instant::now()
      + phoenix_runtime::discord::command_wait().map_or(TOGGLED, |wait| wait.min(TOGGLED));
   let args = serde_json::from_str::<serde_json::Value>(request).unwrap_or_default();
   let value = match name {
      "hello" => {
         serde_json::json!({
            "commands": ANSWERED,
            "library_version": "sunbird compat (no command layer)",
            "protocol_version": 0,
         })
      },
      "voice_state" => voice_self::state_of(user).reply(),
      "voice_participants" => {
         let channel = snowflake(&args, "channel_id").ok_or_else(|| failed("needs channel_id"))?;
         voice_self::participants(&channel)
      },
      "leave_voice" | "start_stream" | "stop_stream" | "start_camera" | "stop_camera" => {
         let _pressing = pressing(deadline).map_err(&failed)?;
         let acting = in_call_switch(user, name, deadline).map_err(|err| failed(&err))?;
         voice_self::state_of(Some(acting)).reply()
      },
      "select_channel" | "jump_to_message" | "select_home" | "set_main_window_visible" => {
         if user.is_some_and(|user| Some(user) != front()) {
            return Err(failed("only the account in front can move its window"));
         }
         let link = link(name, &args).map_err(|err| failed(&err))?;
         let wait = phoenix_runtime::discord::command_wait().map_or(HANDED_OFF, |wait| wait.min(HANDED_OFF));
         hand_off(link.as_deref(), Instant::now() + wait).map_err(|err| failed(&err))?;
         serde_json::Value::Null
      },
      "toggle_self_mute" | "toggle_self_deaf" | "set_self_mute_deaf" => {
         let _pressing = pressing(deadline).map_err(&failed)?;
         let acting = match name {
            "toggle_self_mute" => press(user, "Toggle Mute", deadline).map(|(who, _)| who),
            "toggle_self_deaf" => press(user, "Toggle Deafen", deadline).map(|(who, _)| who),
            _ => set_mute_deaf(user, &args, deadline),
         }
         .map_err(|err| failed(&err))?;
         voice_self::state_of(Some(acting)).reply()
      },
      "set_app_visible" if crate::hidden_video_on() => serde_json::Value::Null,
      "join_voice" | "join_call" => {
         let channel = snowflake(&args, "channel_id").ok_or_else(|| failed("needs channel_id"))?;
         let acting = front().ok_or_else(|| failed("no account in front"))?;
         if user.is_some_and(|user| user != acting) {
            return Err(failed("only the account in front can join a call"));
         }
         join(acting, &channel).map_err(|err| failed(&err))?
      },
      "watch_stream" => {
         let key = args
            .get("stream_key")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| failed("needs stream_key"))?;
         let place = stream_place(key).ok_or_else(|| {
            failed("stream_key is guild:<server>:<channel>:<user> or call:<channel>:<user>")
         })?;
         let acting = front().ok_or_else(|| failed("no account in front"))?;
         if user.is_some_and(|user| user != acting) {
            return Err(failed("only the account in front can watch a stream"));
         }
         watch(acting, place).map_err(|err| failed(&err))?
      },
      "get_local_presence" => {
         let acting = user.or_else(front).ok_or_else(|| failed("no account in front"))?;
         phoenix_runtime::own_presence::of(acting)
            .ok_or_else(|| failed("no presence seen yet"))?
            .reply()
      },
      "publish_presence" => {
         // Discord's RPC socket shows activity for the account in front.
         let acting = front().ok_or_else(|| failed("no account in front"))?;
         if user.is_some_and(|user| user != acting) {
            return Err(failed("only the account in front can publish its presence"));
         }
         publish(acting).map_err(|err| failed(&err))?
      },
      _ => {
         return answer(user, name, &args)
            .map_err(|err| failed(&err))
            .map(|value| reply(&value));
      },
   };
   Ok(reply(&value))
}

fn reply(value: &serde_json::Value) -> String {
   serde_json::json!({ "ok": value }).to_string()
}

/// The commands answered from the cache, Discord's synced settings,
/// Sunbird's switches and Discord's API, as `account` (the signed-in one asked
/// for, or the one in front).
fn answer(
   user: Option<u64>,
   name: &str,
   args: &serde_json::Value,
) -> Result<serde_json::Value, String> {
   // Resolved once: every read and write of one command is this account's.
   let acting = user.or_else(front).ok_or_else(|| "no account in front".to_owned());
   let acting = || acting.clone();
   let account = || acting().map(|id| id.to_string());
   let id = |key: &str| {
      snowflake(args, key)
         .and_then(|id| id.parse::<u64>().ok())
         .ok_or_else(|| format!("needs {key}"))
   };
   match name {
      "local_volume" => settings::local_volume(acting()?, id("user_id")?, args),
      "local_mute" => settings::local_mute(acting()?, id("user_id")?, args),
      "set_local_volume" => {
         let volume = settings::volume_of(args)?;
         settings::set_local(&account()?, acting()?, id("user_id")?, args, |audio| {
            audio.volume = volume;
            Ok(())
         })
      },
      "set_local_mute" => {
         let muted = settings::muted_of(args)?;
         settings::set_local(&account()?, acting()?, id("user_id")?, args, |audio| {
            audio.muted = muted;
            Ok(())
         })
      },
      "voice_input_profile" => settings::voice_input_profile(),
      "set_voice_input_profile" => settings::set_voice_input_profile(args),
      "voice_input_mode" => settings::voice_input_mode(),
      "get_locale" => settings::get_locale(acting()?),
      "get_settings" => settings::get_settings(acting()?),
      "set_setting" => settings::set_setting(&account()?, args),
      "open_dm" => {
         let person = id("user_id")?;
         if user.is_some_and(|user| Some(user) != front()) {
            return Err("only the account in front can open a DM in its window".to_owned());
         }
         let channel = rest::open_dm(&account()?, person)?;
         if front() != Some(acting()?) {
            log::info!("compat: opened a DM; another account is in front now, so it is not shown");
            return Ok(serde_json::json!({ "channel_id": channel }));
         }
         let link = format!("discord://-/channels/@me/{channel}");
         let wait = phoenix_runtime::discord::command_wait().map_or(HANDED_OFF, |wait| wait.min(HANDED_OFF));
         hand_off(Some(&link), Instant::now() + wait)?;
         Ok(serde_json::json!({ "channel_id": channel }))
      },
      "auth_sessions_view" => rest::auth_sessions(&account()?),
      "guild_emojis" => cache::guild_emojis(acting()?, id("guild_id")?),
      "list_guilds" => cache::list_guilds(acting()?),
      "list_unread_channels" => cache::list_unread_channels(acting()?),
      "guild_mute_settings" => cache::guild_mute_settings(acting()?, id("guild_id")?),
      "list_relationships" => {
         // Friends' statuses are kept for whichever account's READY came last.
         let one_account = crate::gateway_send::signed_in_accounts().len() == 1;
         cache::list_relationships(acting()?, args.get("filter").and_then(serde_json::Value::as_str), one_account)
      },
      "ack_guilds" => {
         if user.is_some_and(|user| Some(user) != front()) {
            return Err("only the account in front can mark servers read".to_owned());
         }
         let guilds = args
            .get("guild_ids")
            .and_then(serde_json::Value::as_array)
            .ok_or("needs guild_ids")?
            .iter()
            .map(|guild| {
               match guild {
                  serde_json::Value::String(id) => id.parse::<u64>().ok(),
                  serde_json::Value::Number(id) => id.as_u64(),
                  _ => None,
               }
            })
            .collect::<Option<Vec<u64>>>()
            .ok_or("guild_ids holds ids only")?;
         mark_read(&guilds, acting()?)?;
         Ok(serde_json::Value::Null)
      },
      _ => Err("not in this Discord build (it has no command layer)".to_owned()),
   }
}

/// Marks `guilds` read through the server menu, only while `acting` is in
/// front when Discord's UI thread takes it.
#[cfg(any(x86_desktop, target_os = "macos"))]
fn mark_read(guilds: &[u64], acting: u64) -> Result<(), String> {
   if guilds.is_empty() {
      return Ok(());
   }
   crate::read_state::mark_read_for(guilds, Some(acting)).map_err(|err| err.to_string())
}

#[cfg(not(any(x86_desktop, target_os = "macos")))]
fn mark_read(_guilds: &[u64], _acting: u64) -> Result<(), String> {
   Err("not in this Discord build (it has no command layer)".to_owned())
}

/// Joins voice channel `channel` as `acting`, the account in front, and
/// waits for the account's own voice state to show it; that state.
#[cfg(all(target_os = "linux", x86_desktop))]
fn join(acting: u64, channel: &str) -> Result<serde_json::Value, String> {
   let id = channel.parse::<u64>().map_err(|_| "bad channel_id")?;
   let wait = phoenix_runtime::discord::command_wait().map_or(JOINED, |wait| wait.min(JOINED));
   let deadline = Instant::now() + wait;
   let joined = crate::voice_join::join(acting, id, wait)?;
   if joined == crate::voice_join::Joined::OtherAccount {
      return Err("another account came in front before Discord took the join".to_owned());
   }
   if joined == crate::voice_join::Joined::Started {
      let mut state = voice_self::state_of(Some(acting));
      while state.channel_id.as_deref() != Some(channel) {
         let Some(now) = voice_self::wait_user_change(acting, &state, deadline) else {
            log::info!("compat: joining, the account's voice state does not show it yet");
            break;
         };
         state = now;
      }
   }
   Ok(voice_self::state_of(Some(acting)).reply())
}

#[cfg(not(all(target_os = "linux", x86_desktop)))]
fn join(_acting: u64, _channel: &str) -> Result<serde_json::Value, String> {
   Err("not in this Discord build (it has no command layer)".to_owned())
}

/// The stream a stream key names: `guild:<server>:<channel>:<user>`, or
/// `call:<channel>:<user>` in a direct message call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StreamPlace {
   guild:   Option<u64>,
   channel: u64,
   user:    u64,
}

impl StreamPlace {
   /// The key as Discord writes it.
   fn key(self) -> String {
      self.guild.map_or_else(
         || format!("call:{}:{}", self.channel, self.user),
         |guild| format!("guild:{guild}:{}:{}", self.channel, self.user),
      )
   }
}

/// `key` read as a stream key, ids digits only.
fn stream_place(key: &str) -> Option<StreamPlace> {
   let id = |part: &str| {
      (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
         .then(|| part.parse::<u64>().ok())
         .flatten()
   };
   let parts = key.split(':').collect::<Vec<_>>();
   match parts[..] {
      ["guild", guild, channel, user] => {
         Some(StreamPlace {
            guild:   Some(id(guild)?),
            channel: id(channel)?,
            user:    id(user)?,
         })
      },
      ["call", channel, user] => {
         Some(StreamPlace {
            guild:   None,
            channel: id(channel)?,
            user:    id(user)?,
         })
      },
      _ => None,
   }
}

/// Watches the stream at `place` as `acting`, the account in front, when it
/// is in that call, and waits for its own Stream Watch to go out; its voice
/// state then, the shape the voice actions answer. Without that Stream Watch
/// the watch failed, unless the account already watched that stream.
#[cfg(all(target_os = "linux", x86_desktop))]
fn watch(acting: u64, place: StreamPlace) -> Result<serde_json::Value, String> {
   in_stream_call(&voice_self::state_of(Some(acting)), place)?;
   let key = place.key();
   let wait = phoenix_runtime::discord::command_wait().map_or(WATCHED, |wait| wait.min(WATCHED));
   let deadline = Instant::now() + wait;
   // Registered before the watch is queued, by account and key.
   let expected = voice_self::expect_watch(acting, &key);
   let start = expected.starting();
   // The UI thread asks again (the account may have moved to another call
   // while the watch waited for it), then marks the start right before
   // Discord's Watch: only Stream Watches from then count, and whether it is
   // a repeat (which may send none) is told then.
   let still = move || {
      in_stream_call(&voice_self::state_of(Some(acting)), place)?;
      start.mark();
      Ok(())
   };
   crate::voice_watch::watch(acting, &key, still, wait)?;
   confirmed(&expected, deadline)?;
   Ok(voice_self::state_of(Some(acting)).reply())
}

/// Whether `state`, an account's own voice state, is in the call of the
/// stream at `place`.
#[cfg(all(target_os = "linux", x86_desktop))]
fn in_stream_call(state: &voice_self::OwnVoice, place: StreamPlace) -> Result<(), String> {
   let channel = state.channel_id.as_deref().and_then(|id| id.parse::<u64>().ok());
   let guild = state.guild_id.as_deref().and_then(|id| id.parse::<u64>().ok());
   if channel != Some(place.channel) || guild != place.guild {
      return Err("the account is not in that stream's call".to_owned());
   }
   Ok(())
}

/// Whether a watch Discord took went through: its account's own Stream Watch
/// for that stream, sent after the watch started, was accepted by
/// `deadline`, or, with none, the account was known to watch that stream when
/// the watch started and still is (Discord need not send another for a
/// stream it has open).
#[cfg(all(target_os = "linux", x86_desktop))]
fn confirmed(expected: &voice_self::WatchWait, deadline: Instant) -> Result<(), String> {
   if expected.wait(deadline) {
      return Ok(());
   }
   if expected.repeat() && voice_self::watching(expected.user(), expected.key()) {
      log::info!("compat: watching a stream already open, no new Stream Watch went out");
      return Ok(());
   }
   Err("Discord took the watch, but the account's own Stream Watch did not go out in time".to_owned())
}

#[cfg(not(all(target_os = "linux", x86_desktop)))]
fn watch(_acting: u64, _place: StreamPlace) -> Result<serde_json::Value, String> {
   Err("not in this Discord build (it has no command layer)".to_owned())
}

/// Shows `acting`'s last sent application activity once through Discord's
/// local RPC socket, as that application, and takes it down again: Discord
/// sends the account's presence for each change, and plugins that add to
/// the presence as it goes out add to both.
fn publish(acting: u64) -> Result<serde_json::Value, String> {
   let (application, activity) = phoenix_runtime::own_presence::application_activity(acting)
      .ok_or("no application activity in the presence sent last, so nothing to show again")?;
   let shown = rpc_activity(&activity);
   phoenix_runtime::activity::pulse(acting, application, &shown.to_string(), SHOWN)?;
   Ok(serde_json::Value::Null)
}

/// The fields of a gateway activity an RPC `SET_ACTIVITY` takes.
fn rpc_activity(activity: &serde_json::Value) -> serde_json::Value {
   let mut shown = serde_json::Map::new();
   for key in ["details", "state", "timestamps", "assets", "party"] {
      if let Some(value) = activity.get(key).filter(|value| !value.is_null()) {
         shown.insert(key.to_owned(), value.clone());
      }
   }
   if shown.is_empty() {
      shown.insert("details".to_owned(), activity.get("name").cloned().unwrap_or_default());
   }
   serde_json::Value::Object(shown)
}

/// Whether commands are safe to run here: every command runs through this
/// layer, which answers it without Discord's runner or fails, and never
/// leaves a task half started.
pub const fn in_runtime() -> bool {
   true
}

/// Until when toggles wait: a press in a call that Discord had not confirmed
/// by its deadline may still land, and a second press read from the old state
/// would undo it.
static UNCONFIRMED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// How long an unconfirmed press holds the next one back.
const UNCONFIRMED_HOLD: Duration = Duration::from_secs(3);

fn pressing(deadline: Instant) -> Result<std::sync::MutexGuard<'static, ()>, &'static str> {
   loop {
      let held = UNCONFIRMED_UNTIL
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner)
         .is_some_and(|until| Instant::now() < until);
      if !held {
         match PRESSING.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {},
         }
      }
      if Instant::now() >= deadline {
         return Err(if held {
            "Discord has not confirmed the last toggle yet"
         } else {
            "another toggle is still running"
         });
      }
      std::thread::sleep(Duration::from_millis(10));
   }
}

/// The account in front right now.
fn front() -> Option<u64> {
   match phoenix_runtime::platform().map(phoenix_runtime::Platform::front_account) {
      Some(phoenix_runtime::account::FrontAccount::User(id)) => Some(id),
      _ => None,
   }
}

/// Sets self mute and deafen as `args` asks (`mute`, `deaf`, each optional),
/// pressing each keybind whose state differs, deafen first (undeafening also
/// restores the mute Discord had before). Only in a call, where the state is
/// known from the gateway, and each press must be confirmed by the account's
/// own voice state; returns the account that was in front.
fn set_mute_deaf(user: Option<u64>, args: &serde_json::Value, deadline: Instant) -> Result<u64, String> {
   let want = |key: &str| args.get(key).and_then(serde_json::Value::as_bool);
   let mut acting = user.or_else(front).ok_or("no account in front")?;
   let state = voice_self::state_of(Some(acting));
   if state.channel_id.is_none() {
      return Err("not in a call, so the mute state can't be read".to_owned());
   }
   let unconfirmed = |label: &str| format!("Discord did not confirm {label} in time");
   if let Some(deaf) = want("deaf")
      && state.self_deaf != deaf
   {
      let (who, now) = press(Some(acting), "Toggle Deafen", deadline)?;
      acting = who;
      if now.is_none_or(|now| now.self_deaf != deaf) {
         return Err(unconfirmed("Toggle Deafen"));
      }
   }
   if let Some(mute) = want("mute")
      && voice_self::state_of(Some(acting)).self_mute != mute
   {
      let (who, now) = press(Some(acting), "Toggle Mute", deadline)?;
      acting = who;
      if now.is_none_or(|now| now.self_mute != mute) {
         return Err(unconfirmed("Toggle Mute"));
      }
   }
   Ok(acting)
}

/// `name`'s keybind, pressed only when the account's state differs from what
/// `name` asks: leaving only in a call, Go Live and the camera only in one and
/// only to change them.
fn in_call_switch(user: Option<u64>, name: &str, deadline: Instant) -> Result<u64, String> {
   let acting = user.or_else(front).ok_or("no account in front")?;
   let state = voice_self::state_of(Some(acting));
   if state.channel_id.is_none() {
      return Err("not in a call".to_owned());
   }
   let label = match name {
      "leave_voice" => "Disconnect From Voice",
      "start_stream" | "stop_stream" if state.streaming == (name == "start_stream") => return Ok(acting),
      "start_stream" | "stop_stream" => "Toggle Screen Share",
      "start_camera" | "stop_camera" if state.self_video == (name == "start_camera") => return Ok(acting),
      _ => "Toggle Camera",
   };
   press(Some(acting), label, deadline).map(|(who, _)| who)
}

/// The id at `key` in `args`, a string or a number of digits only.
fn snowflake(args: &serde_json::Value, key: &str) -> Option<String> {
   let id = match args.get(key)? {
      serde_json::Value::String(id) => id.clone(),
      serde_json::Value::Number(id) => id.to_string(),
      _ => return None,
   };
   (!id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit())).then_some(id)
}

/// The Discord link `name` opens: a channel (`guild_id` or a DM's `@me`), a
/// message in one, or Home; `None` only brings the window up.
fn link(name: &str, args: &serde_json::Value) -> Result<Option<String>, String> {
   let guild = || snowflake(args, "guild_id").unwrap_or_else(|| "@me".to_owned());
   let channel = || snowflake(args, "channel_id").ok_or("needs channel_id");
   Ok(match name {
      "select_channel" => Some(format!("discord://-/channels/{}/{}", guild(), channel()?)),
      "jump_to_message" => {
         let message = snowflake(args, "message_id").ok_or("needs message_id")?;
         Some(format!("discord://-/channels/{}/{}/{message}", guild(), channel()?))
      },
      "select_home" => Some("discord://-/channels/@me".to_owned()),
      _ if args.get("visible").and_then(serde_json::Value::as_bool) == Some(false) => {
         return Err("only showing the window is supported".to_owned());
      },
      _ => None,
   })
}

/// Hands `link` (or nothing, which only brings the window up) to the
/// running Discord through its own single-instance hand-off: Discord's own
/// executable, started without Sunbird, passes it on and exits. Killed if it
/// hasn't by `deadline`.
fn hand_off(link: Option<&str>, deadline: Instant) -> Result<(), String> {
   let exe = std::env::current_exe().map_err(|err| format!("no executable: {err}"))?;
   let mut command = Command::new(exe);
   command
      .args(link)
      .env_remove("LD_PRELOAD")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
   let mut child = command.spawn().map_err(|err| format!("hand-off: {err}"))?;
   loop {
      match child.try_wait() {
         Ok(Some(status)) if status.success() => return Ok(()),
         Ok(Some(status)) => return Err(format!("hand-off: Discord's executable ended with {status}")),
         Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
         Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("hand-off: Discord's executable didn't hand the link over in time".to_owned());
         },
      }
   }
}

/// Presses the keybind Discord registered with the portal as `label`, and
/// waits until `deadline` for the acting account's own voice state to change.
/// Keybinds act on the window's account: the account in front is read right
/// before the press, and when `user` is given it must be that one. Returns
/// who was in front and their state once it changed (`None`: not seen in
/// time, and in a call further toggles wait [`UNCONFIRMED_HOLD`]).
fn press(
   user: Option<u64>,
   label: &str,
   deadline: Instant,
) -> Result<(u64, Option<voice_self::OwnVoice>), String> {
   let listed = hyprctl(&["globalshortcuts"], deadline)?;
   let id = shortcut_id(&listed, label).ok_or_else(|| {
      format!(
         "no \"{label}\" keybind: set one in Discord's Keybinds settings (any keys) so the \
          desktop can press it"
      )
   })?;
   let acting = front().ok_or("no account in front")?;
   if user.is_some_and(|user| user != acting) {
      return Err("only the account in front can toggle its voice".to_owned());
   }
   let before = voice_self::state_of(Some(acting));
   let pressed = hyprctl(&["dispatch", "global", &format!("{APP}:{id}")], deadline)?;
   if pressed.trim() != "ok" {
      return Err(format!("hyprctl: {}", pressed.trim()));
   }
   let now = voice_self::wait_user_change(acting, &before, deadline);
   if now.is_none() {
      log::info!("compat: pressed {label}, no change to the account's voice state seen in time");
      if before.channel_id.is_some() {
         *UNCONFIRMED_UNTIL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now() + UNCONFIRMED_HOLD);
      }
   }
   Ok((acting, now))
}

/// The shortcut id of `label` in `hyprctl globalshortcuts` output, whose
/// lines read `<app>:<id> -> <label>`.
fn shortcut_id<'a>(listed: &'a str, label: &str) -> Option<&'a str> {
   listed.lines().find_map(|line| {
      let (name, description) = line.split_once(" -> ")?;
      let id = name.strip_prefix(APP)?.strip_prefix(':')?;
      // "Disconnect From Voice" may carry a word more ("... Channel").
      let description = description.trim().to_ascii_lowercase();
      let label = label.to_ascii_lowercase();
      let named = description == label
         || (label == "disconnect from voice" && description.starts_with(&label));
      (named && !id.is_empty()).then_some(id)
   })
}

/// Runs `hyprctl` with `args` (no shell), killed at `deadline`. Its output
/// is read on its own thread meanwhile, so a long listing never fills the
/// pipe and stalls it.
fn hyprctl(args: &[&str], deadline: Instant) -> Result<String, String> {
   use std::io::Read as _;
   let mut child = Command::new("hyprctl")
      .args(args)
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|err| format!("hyprctl: {err} (global shortcuts need Hyprland)"))?;
   let mut stdout = child.stdout.take().ok_or("hyprctl: no output pipe")?;
   let reader = std::thread::spawn(move || {
      let mut bytes = Vec::new();
      // At most 1 MiB: a listing is a few kilobytes.
      let _ = stdout.by_ref().take(1 << 20).read_to_end(&mut bytes);
      bytes
   });
   let status = loop {
      match child.try_wait() {
         Ok(Some(status)) => break status,
         Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
         Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("hyprctl {} took too long", args[0]));
         },
      }
   };
   let bytes = reader.join().unwrap_or_default();
   if !status.success() {
      return Err(format!("hyprctl {}: {status}", args[0]));
   }
   Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_a_keybind_by_its_label() {
      let listed = "desktop:menu.root -> Toggle the root menu\n\
                    com.discord.libdiscord:CTRL+grave -> Open Soundboard (Hold)\n\
                    com.discord.libdiscord:CTRL+SHIFT+ALT+M -> Toggle Mute\n\
                    other:CTRL+SHIFT+ALT+D -> Toggle Deafen\n";
      assert_eq!(shortcut_id(listed, "Toggle Mute"), Some("CTRL+SHIFT+ALT+M"));
      assert_eq!(shortcut_id(listed, "toggle mute"), Some("CTRL+SHIFT+ALT+M"));
      assert_eq!(shortcut_id(listed, "Toggle Deafen"), None);
      assert_eq!(shortcut_id(listed, "Open Soundboard (Hold)"), Some("CTRL+grave"));
      let leave = "com.discord.libdiscord:CTRL+F8 -> Disconnect From Voice Channel\n";
      assert_eq!(shortcut_id(leave, "Disconnect From Voice"), Some("CTRL+F8"));
   }

   #[test]
   fn links_take_only_ids() {
      let args = serde_json::json!({"channel_id": "123", "guild_id": 456});
      assert_eq!(
         link("select_channel", &args).unwrap().as_deref(),
         Some("discord://-/channels/456/123")
      );
      let dm = serde_json::json!({"channel_id": "123"});
      assert_eq!(link("select_channel", &dm).unwrap().as_deref(), Some("discord://-/channels/@me/123"));
      let bad = serde_json::json!({"channel_id": "1/../2"});
      assert!(link("select_channel", &bad).is_err());
      let message = serde_json::json!({"channel_id": "1", "guild_id": "2", "message_id": "3"});
      assert_eq!(
         link("jump_to_message", &message).unwrap().as_deref(),
         Some("discord://-/channels/2/1/3")
      );
      assert_eq!(link("set_main_window_visible", &serde_json::json!({"visible": true})).unwrap(), None);
      assert!(link("set_main_window_visible", &serde_json::json!({"visible": false})).is_err());
   }

   #[test]
   fn stream_keys_take_only_ids() {
      let server = stream_place("guild:900000000000000601:900000000000000602:900000000000000603").unwrap();
      assert_eq!(server.guild, Some(900_000_000_000_000_601));
      assert_eq!(server.channel, 900_000_000_000_000_602);
      assert_eq!(server.user, 900_000_000_000_000_603);
      assert_eq!(server.key(), "guild:900000000000000601:900000000000000602:900000000000000603");
      let call = stream_place("call:900000000000000602:900000000000000603").unwrap();
      assert_eq!(call.guild, None);
      assert_eq!(call.key(), "call:900000000000000602:900000000000000603");
      // Leading zeros are written as Discord writes the id.
      assert_eq!(stream_place("call:007:8").unwrap().key(), "call:7:8");
      for bad in ["", "guild:1:2", "call:1", "call:1:2:3", "guild:+1:2:3", "call:1: 2", "call::2", "other:1:2", "guild:1:2:x"] {
         assert_eq!(stream_place(bad), None, "{bad}");
      }
   }

   #[cfg(all(target_os = "linux", x86_desktop))]
   #[test]
   fn a_watch_counts_only_once_its_stream_watch_went_out() {
      let (me, streamer) = (900_000_000_000_000_801, "900000000000000802");
      let key = "guild:900000000000000803:900000000000000804:900000000000000802";
      let watch = r#"{"op":20,"d":{"stream_key":"guild:900000000000000803:900000000000000804:900000000000000802"}}"#;
      let soon = || Instant::now() + Duration::from_millis(30);
      let started = |expected: &voice_self::WatchWait| expected.starting().mark();
      // A send hook dropped it, so nothing went out: no watch.
      let expected = voice_self::expect_watch(me, key);
      started(&expected);
      assert!(confirmed(&expected, soon()).is_err());
      // It went out.
      let expected = voice_self::expect_watch(me, key);
      started(&expected);
      voice_self::sent(watch, me);
      assert_eq!(confirmed(&expected, soon()), Ok(()));
      // A repeat with no new Stream Watch counts while the account still
      // watches that stream, and only then.
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000000803","channel_id":"900000000000000804"}}"#, me);
      voice_self::dispatch(&format!(
         r#"{{"user_id":"{streamer}","guild_id":"900000000000000803","channel_id":"900000000000000804","self_stream":true}}"#
      ));
      assert!(!voice_self::watching(me, key), "joining ends the watches from before");
      voice_self::sent(watch, me);
      assert!(voice_self::watching(me, key));
      let expected = voice_self::expect_watch(me, key);
      started(&expected);
      assert_eq!(confirmed(&expected, soon()), Ok(()));
      // Closed after it started: an error again.
      let expected = voice_self::expect_watch(me, key);
      started(&expected);
      voice_self::sent(&watch.replace("\"op\":20", "\"op\":19"), me);
      assert!(confirmed(&expected, soon()).is_err());
   }

   #[cfg(all(target_os = "linux", x86_desktop))]
   #[test]
   fn a_queued_watch_never_claims_one_that_closed() {
      let me = 900_000_000_000_000_811;
      let key = "guild:900000000000000813:900000000000000814:900000000000000812";
      let watch = r#"{"op":20,"d":{"stream_key":"guild:900000000000000813:900000000000000814:900000000000000812"}}"#;
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000000813","channel_id":"900000000000000814"}}"#, me);
      voice_self::dispatch(
         r#"{"user_id":"900000000000000812","guild_id":"900000000000000813","channel_id":"900000000000000814","self_stream":true}"#,
      );
      // Queued; another action opens the stream and closes it again before
      // the UI thread starts this one, whose own Stream Watch then fails.
      let expected = voice_self::expect_watch(me, key);
      voice_self::sent(watch, me);
      voice_self::sent(&watch.replace("\"op\":20", "\"op\":19"), me);
      expected.starting().mark();
      assert!(confirmed(&expected, Instant::now() + Duration::from_millis(30)).is_err());
   }

   #[cfg(all(target_os = "linux", x86_desktop))]
   #[test]
   fn a_watch_accepted_after_its_deadline_fails() {
      let me = 900_000_000_000_000_821;
      let key = "call:900000000000000822:900000000000000823";
      // The UI thread took it just before the deadline; its Stream Watch is
      // accepted in the grace after it.
      let expected = voice_self::expect_watch(me, key);
      expected.starting().mark();
      let deadline = Instant::now();
      std::thread::sleep(Duration::from_millis(5));
      voice_self::sent(r#"{"op":20,"d":{"stream_key":"call:900000000000000822:900000000000000823"}}"#, me);
      assert!(confirmed(&expected, deadline).is_err());
   }

   #[cfg(all(target_os = "linux", x86_desktop))]
   #[test]
   fn a_queued_watch_asks_for_the_call_again() {
      let me = 900_000_000_000_000_901;
      let place = stream_place("guild:900000000000000902:900000000000000903:900000000000000904").unwrap();
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000000902","channel_id":"900000000000000903"}}"#, me);
      assert_eq!(in_stream_call(&voice_self::state_of(Some(me)), place), Ok(()));
      // Moved to another channel of the same server while the watch waited.
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000000902","channel_id":"900000000000000905"}}"#, me);
      assert!(in_stream_call(&voice_self::state_of(Some(me)), place).is_err());
      // Or to a DM call with the same channel number.
      let call = stream_place("call:900000000000000903:900000000000000904").unwrap();
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000000902","channel_id":"900000000000000903"}}"#, me);
      assert!(in_stream_call(&voice_self::state_of(Some(me)), call).is_err());
      voice_self::sent(r#"{"op":4,"d":{"guild_id":null,"channel_id":null}}"#, me);
      assert!(in_stream_call(&voice_self::state_of(Some(me)), place).is_err());
   }
}
