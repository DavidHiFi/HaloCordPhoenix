//! Voice states kept from the gateway for clients without libdiscord's
//! `voice_state` command (Discord 2.0.101321 removed the command layer).
//!
//! Two sources: the Voice State Update frames (op 4) the client itself sends
//! when it joins, leaves, mutes or deafens, which carry its intent at once,
//! and Discord's `VOICE_STATE_UPDATE` dispatches, kept for every user by id,
//! which also carry the server's mute and the Go Live flag. Op 4 has no user
//! id, so it counts for the account whose gateway socket sent it (the caller
//! tells, from the socket's Identify or Resume), and only once the socket took
//! it. The reply has the command's shape: `channel_id` and
//! `guild_id` (null outside a call), `connected`, `self_mute`, `self_deaf`,
//! `self_video`, `streaming`, `mute` and `muted` (the server's), `deaf` and
//! `suppress`. libdiscord's `muted` also counted the input device's own mute
//! switch; nothing in the gateway carries that, so here it is the server's
//! mute alone.

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      Condvar,
      Mutex,
      PoisonError,
   },
   time::Instant,
};

use serde::Deserialize;

#[expect(clippy::struct_excessive_bools, reason = "the flags of Discord's voice state")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnVoice {
   pub channel_id: Option<String>,
   pub guild_id:   Option<String>,
   pub self_mute:  bool,
   pub self_deaf:  bool,
   pub self_video: bool,
   pub streaming:  bool,
   pub mute:       bool,
   pub deaf:       bool,
   pub suppress:   bool,
}

impl OwnVoice {
   /// The reply `voice_state` gave, as the voice interface and plugins read it.
   #[must_use]
   pub fn reply(&self) -> serde_json::Value {
      serde_json::json!({
         "channel_id": self.channel_id,
         "guild_id": self.guild_id,
         "connected": self.channel_id.is_some(),
         "self_mute": self.self_mute,
         "self_deaf": self.self_deaf,
         "self_video": self.self_video,
         "streaming": self.streaming,
         "mute": self.mute,
         "muted": self.mute,
         "deaf": self.deaf,
         "suppress": self.suppress,
      })
   }
}

/// Beyond this many users, those outside any call are dropped first.
const KEPT_USERS: usize = 5000;

/// By user id, with a count of changes. Each change wakes [`wait_user_change`].
static STATES: Mutex<(u64, BTreeMap<u64, OwnVoice>)> = Mutex::new((0, BTreeMap::new()));
static CHANGED: Condvar = Condvar::new();

#[expect(clippy::struct_excessive_bools, reason = "the flags of Discord's voice state")]
#[derive(Deserialize)]
struct Dispatch {
   user_id:     String,
   channel_id:  Option<String>,
   guild_id:    Option<String>,
   #[serde(default)]
   self_mute:   bool,
   #[serde(default)]
   self_deaf:   bool,
   #[serde(default)]
   self_video:  bool,
   #[serde(default)]
   self_stream: bool,
   #[serde(default)]
   mute:        bool,
   #[serde(default)]
   deaf:        bool,
   #[serde(default)]
   suppress:    bool,
}

#[derive(Deserialize)]
struct Frame {
   op: u32,
   d:  Option<serde_json::Value>,
}

/// The account in front right now, whose window sends op 4.
#[must_use]
pub fn front() -> Option<u64> {
   match crate::platform()?.front_account() {
      crate::account::FrontAccount::User(id) => Some(id),
      _ => None,
   }
}

/// Applies a change to `user`'s voice state, from whatever saw it: the
/// account's own op 4, a dispatch or a server's snapshot. A change of call
/// (left, moved, or moved out and back by a moderator) ends every stream the
/// user watched in the old one.
fn change(user: u64, apply: impl FnOnce(&mut OwnVoice)) {
   let (stopped, moved) = {
      let mut states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
      let state = states.1.entry(user).or_default();
      let before = state.clone();
      apply(state);
      let stopped = before.streaming && !state.streaming;
      let moved = before.channel_id != state.channel_id;
      if *state != before {
         states.0 += 1;
         CHANGED.notify_all();
      }
      if states.1.len() > KEPT_USERS {
         states.1.retain(|_, state| state.channel_id.is_some());
      }
      drop(states);
      (stopped, moved)
   };
   if moved {
      watches().watching.remove(&user);
   }
   if stopped {
      stream_ended(user);
   }
}

/// A voice state inside a server's `voice_states`.
///
/// Its server is the server's own id.
#[expect(clippy::struct_excessive_bools, reason = "the flags of Discord's voice state")]
#[derive(Deserialize)]
struct Seated {
   user_id:     String,
   channel_id:  Option<String>,
   #[serde(default)]
   self_mute:   bool,
   #[serde(default)]
   self_deaf:   bool,
   #[serde(default)]
   self_video:  bool,
   #[serde(default)]
   self_stream: bool,
   #[serde(default)]
   mute:        bool,
   #[serde(default)]
   deaf:        bool,
   #[serde(default)]
   suppress:    bool,
}

#[derive(Deserialize)]
struct Guild {
   id:           String,
   #[serde(default)]
   voice_states: Vec<Seated>,
}

#[derive(Deserialize)]
struct Guilds {
   #[serde(default)]
   guilds: Vec<Guild>,
}

fn seat(guild: &str, seated: Seated) {
   let Ok(user) = seated.user_id.parse::<u64>() else {
      return;
   };
   change(user, |state| {
      let in_call = seated.channel_id.is_some();
      state.channel_id = seated.channel_id;
      state.guild_id = in_call.then(|| guild.to_owned());
      state.self_mute = seated.self_mute;
      state.self_deaf = seated.self_deaf;
      state.self_video = seated.self_video;
      state.streaming = in_call && seated.self_stream;
      state.mute = seated.mute;
      state.deaf = seated.deaf;
      state.suppress = seated.suppress;
   });
}

/// Takes everyone already in a server's call from `READY_SUPPLEMENTAL`'s
/// `guilds[].voice_states`.
pub fn guilds(json: &str) {
   if let Ok(Guilds { guilds }) = serde_json::from_str::<Guilds>(json) {
      for guild in guilds {
         for seated in guild.voice_states {
            seat(&guild.id, seated);
         }
      }
   }
}

/// Takes everyone in a server's calls from its `GUILD_CREATE`.
pub fn guild(json: &str) {
   if !json.contains("\"voice_states\":[{") {
      return;
   }
   if let Ok(guild) = serde_json::from_str::<Guild>(json) {
      for seated in guild.voice_states {
         seat(&guild.id, seated);
      }
   }
}

/// Everyone in voice channel `channel`, as libdiscord's `voice_participants`
/// listed them: `user_id`, `muted`, `deafened`, `video`, `streaming`,
/// `speaking` (never known here: always false).
#[must_use]
pub fn participants(channel: &str) -> serde_json::Value {
   let seated = STATES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .1
      .iter()
      .filter(|(_, state)| state.channel_id.as_deref() == Some(channel))
      .map(|(user, state)| (*user, state.clone()))
      .collect::<Vec<_>>();
   seated
      .iter()
      .map(|(user, state)| {
         serde_json::json!({
            "user_id": user.to_string(),
            "muted": state.self_mute || state.mute,
            "deafened": state.self_deaf || state.deaf,
            "video": state.self_video,
            "streaming": state.streaming,
            "speaking": false,
         })
      })
      .collect()
}

/// Takes the voice states a gateway dispatch `name` carries in `json`.
pub fn dispatched(name: &str, json: Option<&str>) {
   match (name, json) {
      ("VOICE_STATE_UPDATE", Some(json)) => dispatch(json),
      ("READY_SUPPLEMENTAL", Some(json)) => guilds(json),
      ("GUILD_CREATE", Some(json)) => guild(json),
      ("STREAM_DELETE", Some(json)) => stream_deleted(json),
      _ => {},
   }
}

/// Takes a `VOICE_STATE_UPDATE` dispatch's `json`, for the user it names.
pub fn dispatch(json: &str) {
   let Ok(update) = serde_json::from_str::<Dispatch>(json) else {
      return;
   };
   let Ok(user) = update.user_id.parse::<u64>() else {
      return;
   };
   change(user, |state| {
      let in_call = update.channel_id.is_some();
      state.channel_id = update.channel_id;
      state.guild_id = if in_call { update.guild_id } else { None };
      state.self_mute = update.self_mute;
      state.self_deaf = update.self_deaf;
      state.self_video = update.self_video;
      state.streaming = in_call && update.self_stream;
      state.mute = update.mute;
      state.deaf = update.deaf;
      state.suppress = update.suppress;
   });
}

/// Takes a `STREAM_DELETE` dispatch's `json`: the stream it names closed for
/// the account whose socket got it. The dispatch doesn't say which account
/// that is, so every account forgets watching it; one that still does sends
/// a new Stream Watch for its next watch, so this only ever errs towards
/// asking for one.
fn stream_deleted(json: &str) {
   #[derive(Deserialize)]
   struct Deleted {
      stream_key: String,
   }
   let Ok(Deleted { stream_key }) = serde_json::from_str::<Deleted>(json) else {
      return;
   };
   for keys in watches().watching.values_mut() {
      keys.remove(&stream_key);
   }
}

/// Whether `frame_json` may be one [`sent`] takes. Cheap: most frames are
/// heartbeats and presence.
#[must_use]
pub fn wants(frame_json: &str) -> bool {
   ["\"op\":4,", "\"op\":4}", "\"op\":18", "\"op\":19", "\"op\":20"]
      .iter()
      .any(|needle| frame_json.contains(needle))
}

/// The channel and the user a stream key names, its last two parts
/// (`guild:<server>:<channel>:<user>` or `call:<channel>:<user>`).
fn stream_of(key: &str) -> Option<(&str, u64)> {
   let mut parts = key.rsplit(':');
   let user = parts.next()?.parse().ok()?;
   let channel = parts.next().filter(|channel| !channel.is_empty())?;
   Some((channel, user))
}

/// A watch waiting for its account's own Stream Watch.
struct Pending {
   user:    u64,
   key:     String,
   /// Set right before Discord's Watch is called ([`WatchStart::mark`]):
   /// only a Stream Watch from then on is this watch's.
   started: bool,
   /// When the socket accepted the first Stream Watch for its stream since
   /// it started.
   seen:    Option<Instant>,
   /// Whether the account was known to watch the stream when it started (a
   /// repeat, for which Discord need not send another).
   repeat:  bool,
}

/// What is known of each account's stream watching: the watches waiting for
/// their own Stream Watch (op 20), by a number of their own; by account the
/// streams it sent a Stream Watch for that nothing has ended since; and the
/// gateway session each account's knowledge comes from (`None`: one its own
/// Identify started, whose id is not seen).
struct Watches {
   next:     u64,
   pending:  BTreeMap<u64, Pending>,
   watching: BTreeMap<u64, BTreeSet<String>>,
   sessions: BTreeMap<u64, Option<String>>,
}

static WATCHES: Mutex<Watches> = Mutex::new(Watches {
   next:     0,
   pending:  BTreeMap::new(),
   watching: BTreeMap::new(),
   sessions: BTreeMap::new(),
});
static WATCHED: Condvar = Condvar::new();

fn watches() -> std::sync::MutexGuard<'static, Watches> {
   WATCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `user`'s own Stream Watch for `key` went out (its socket accepted it just
/// now): every started watch waiting for that one sees it, whatever else went
/// out before it looks.
fn watched(user: u64, key: String) {
   {
      let now = Instant::now();
      let mut watches = watches();
      for pending in watches.pending.values_mut() {
         if pending.started && pending.user == user && pending.key == key {
            pending.seen.get_or_insert(now);
         }
      }
      watches.watching.entry(user).or_default().insert(key);
   }
   WATCHED.notify_all();
}

/// `user` stopped streaming: nobody watches their stream any more.
fn stream_ended(user: u64) {
   let mut watches = watches();
   for keys in watches.watching.values_mut() {
      keys.retain(|key| stream_of(key).is_none_or(|(_, streamer)| streamer != user));
   }
}

/// A watch waiting for its account's own Stream Watch for one stream, from
/// [`expect_watch`]. It stops waiting when dropped.
#[must_use]
pub struct WatchWait {
   id:   u64,
   user: u64,
   key:  String,
}

/// Registers a wait for `user`'s own Stream Watch for stream `key`.
///
/// Called before the watch is queued; Stream Watches count only from
/// [`WatchStart::mark`], right before Discord's Watch is called, and each one
/// from then counts, whatever went out after it.
pub fn expect_watch(user: u64, key: &str) -> WatchWait {
   let mut watches = watches();
   watches.next += 1;
   let id = watches.next;
   watches.pending.insert(id, Pending {
      user,
      key: key.to_owned(),
      started: false,
      seen: None,
      repeat: false,
   });
   drop(watches);
   WatchWait {
      id,
      user,
      key: key.to_owned(),
   }
}

impl WatchWait {
   /// The account it waits for.
   #[must_use]
   pub const fn user(&self) -> u64 {
      self.user
   }

   /// The stream it waits for.
   #[must_use]
   pub fn key(&self) -> &str {
      &self.key
   }

   /// Its start, for Discord's UI thread to mark.
   #[must_use]
   pub fn starting(&self) -> WatchStart {
      WatchStart {
         id:   self.id,
         user: self.user,
         key:  self.key.clone(),
      }
   }

   /// Whether the account was known to watch the stream when the watch
   /// started.
   #[must_use]
   pub fn repeat(&self) -> bool {
      watches().pending.get(&self.id).is_some_and(|pending| pending.repeat)
   }

   /// Waits until `deadline` for the Stream Watch; whether its socket
   /// accepted one by `deadline` (one accepted later never counts, however
   /// soon this looks).
   #[must_use]
   pub fn wait(&self, deadline: Instant) -> bool {
      let mut watches = watches();
      loop {
         if let Some(at) = watches.pending.get(&self.id).and_then(|pending| pending.seen) {
            return at <= deadline;
         }
         let left = deadline.saturating_duration_since(Instant::now());
         if left.is_zero() {
            return false;
         }
         watches = WATCHED
            .wait_timeout(watches, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
      }
   }
}

impl Drop for WatchWait {
   fn drop(&mut self) {
      watches().pending.remove(&self.id);
   }
}

/// A watch's start, from [`WatchWait::starting`].
pub struct WatchStart {
   id:   u64,
   user: u64,
   key:  String,
}

impl WatchStart {
   /// Discord's Watch is about to be called: Stream Watches count from now,
   /// none from before, and whether this is a repeat is told now.
   pub fn mark(self) {
      let repeat = watching(self.user, &self.key);
      if let Some(pending) = watches().pending.get_mut(&self.id) {
         pending.started = true;
         pending.seen = None;
         pending.repeat = repeat;
      }
   }
}

/// A gateway handshake (`frame_json`, an Identify or a Resume) went out on a
/// socket of `user`, the account its credential named (`None`: none the
/// loader can tell).
///
/// An Identify starts a new session: none of the account's watches carry
/// over. A Resume keeps them only when it resumes the session they were seen
/// in: the one its own last Identify started, or the session id its last
/// Resume named.
pub fn handshake(user: Option<u64>, frame_json: &str) {
   let Some(user) = user else {
      return;
   };
   let Ok(Frame { op: op @ (2 | 6), d }) = serde_json::from_str::<Frame>(frame_json) else {
      return;
   };
   let mut watches = watches();
   if op == 2 {
      watches.watching.remove(&user);
      watches.sessions.insert(user, None);
      return;
   }
   let resumed = d
      .as_ref()
      .and_then(|d| d.get("session_id"))
      .and_then(serde_json::Value::as_str)
      .map(str::to_owned);
   let same = match (watches.sessions.get(&user), &resumed) {
      (Some(None), Some(_)) => true,
      (Some(Some(known)), Some(id)) => known == id,
      _ => false,
   };
   if !same {
      watches.watching.remove(&user);
   }
   watches.sessions.insert(user, resumed);
}

/// Whether `user` is known to be watching stream `key`.
///
/// Its own Stream Watch for it went out in its current gateway session, it
/// has not ended that watch (op 19), Discord has not closed it
/// (`STREAM_DELETE`), its call has not changed since (by its own op 4, a
/// dispatch or a snapshot), and the streamer is still seen streaming in that
/// call.
#[must_use]
pub fn watching(user: u64, key: &str) -> bool {
   let Some((channel, streamer)) = stream_of(key) else {
      return false;
   };
   if !watches().watching.get(&user).is_some_and(|keys| keys.contains(key)) {
      return false;
   }
   let states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
   let in_call = |id| {
      states
         .1
         .get(&id)
         .filter(|state| state.channel_id.as_deref() == Some(channel))
   };
   in_call(user).is_some() && in_call(streamer).is_some_and(|state| state.streaming)
}

/// What a voice frame the client sends changes, read before the frame goes
/// out (the socket takes its text over) and applied by [`took`] once the
/// socket accepted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
   /// Voice State Update (op 4): the channel (none: left) and its server,
   /// and the switches it carries.
   VoiceState {
      channel_id: Option<String>,
      guild_id:   Option<String>,
      self_mute:  Option<bool>,
      self_deaf:  Option<bool>,
      self_video: Option<bool>,
   },
   /// Go Live's start (op 18).
   StreamStart,
   /// Stream Delete (op 19), with its stream key: the account's own Go Live
   /// ending, or its watch of someone else's stream.
   StreamEnd(Option<String>),
   /// Stream Watch (op 20), with its stream key.
   StreamWatch(String),
}

/// What `frame_json`, a frame the client sends, changes; `None` for a frame
/// that changes nothing here.
///
/// Read: its own Voice State Update (op 4), Go Live's start (op 18) and end
/// (op 19, which also ends watching someone else's stream: that one names the
/// other user), and Stream Watch (op 20).
#[must_use]
pub fn read_sent(frame_json: &str) -> Option<Sent> {
   if !wants(frame_json) {
      return None;
   }
   let Ok(Frame { op, d: Some(d) }) = serde_json::from_str::<Frame>(frame_json) else {
      return None;
   };
   let text = |key: &str| d.get(key).and_then(serde_json::Value::as_str).map(str::to_owned);
   let flag = |key: &str| d.get(key).and_then(serde_json::Value::as_bool);
   match op {
      4 => {
         Some(Sent::VoiceState {
            channel_id: text("channel_id"),
            guild_id:   text("guild_id"),
            self_mute:  flag("self_mute"),
            self_deaf:  flag("self_deaf"),
            self_video: flag("self_video"),
         })
      },
      18 => Some(Sent::StreamStart),
      19 => Some(Sent::StreamEnd(text("stream_key"))),
      20 => text("stream_key").map(Sent::StreamWatch),
      _ => None,
   }
}

/// Applies `sent` for `me`, the account whose gateway socket accepted it.
pub fn took(sent: Sent, me: u64) {
   match sent {
      Sent::VoiceState {
         channel_id,
         guild_id,
         self_mute,
         self_deaf,
         self_video,
      } => {
         // Leaving or changing calls ends every watch in the old one
         // ([`change`]).
         change(me, |state| {
            if channel_id != state.channel_id {
               state.streaming = false;
               state.mute = false;
               state.deaf = false;
               state.suppress = false;
            }
            state.guild_id = if channel_id.is_some() { guild_id } else { None };
            state.channel_id = channel_id;
            if let Some(value) = self_mute {
               state.self_mute = value;
            }
            if let Some(value) = self_deaf {
               state.self_deaf = value;
            }
            if let Some(value) = self_video {
               state.self_video = value;
            }
         });
      },
      Sent::StreamStart => change(me, |state| state.streaming = state.channel_id.is_some()),
      Sent::StreamEnd(key) => {
         if let Some(key) = &key
            && let Some(keys) = watches().watching.get_mut(&me)
         {
            keys.remove(key);
         }
         if key.as_deref().is_none_or(|key| stream_of(key).map(|(_, user)| user) == Some(me)) {
            change(me, |state| state.streaming = false);
         }
      },
      Sent::StreamWatch(key) => watched(me, key),
   }
}

/// Takes a frame the client sent as `frame_json`, exactly as it went out, for
/// `me`, the account whose socket sent it: [`read_sent`], then [`took`].
pub fn sent(frame_json: &str, me: u64) {
   if let Some(sent) = read_sent(frame_json) {
      took(sent, me);
   }
}

/// `user`'s voice state, or the account in front's when `None`: all off and
/// no channel before anything was seen.
#[must_use]
pub fn state_of(user: Option<u64>) -> OwnVoice {
   let Some(user) = user.or_else(front) else {
      return OwnVoice::default();
   };
   STATES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .1
      .get(&user)
      .cloned()
      .unwrap_or_default()
}

/// Waits until `deadline` for `user`'s state to differ from `before`; the
/// state then, if it did.
#[must_use]
pub fn wait_user_change(user: u64, before: &OwnVoice, deadline: std::time::Instant) -> Option<OwnVoice> {
   let mut states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
   loop {
      let now = states.1.get(&user).cloned().unwrap_or_default();
      if now != *before {
         return Some(now);
      }
      let left = deadline.saturating_duration_since(std::time::Instant::now());
      if left.is_zero() {
         return None;
      }
      states = CHANGED
         .wait_timeout(states, left)
         .unwrap_or_else(PoisonError::into_inner)
         .0;
   }
}

#[cfg(test)]
mod tests {
   use std::time::Duration;

   use super::*;

   #[test]
   fn a_dispatch_counts_for_the_user_it_names() {
      let (me, other) = (900_000_000_000_000_101, 900_000_000_000_000_102);
      dispatch(r#"{"user_id":"900000000000000102","channel_id":"5","guild_id":"6","self_mute":true}"#);
      assert_eq!(state_of(Some(me)), OwnVoice::default());
      assert!(state_of(Some(other)).self_mute);
      dispatch(
         r#"{"user_id":"900000000000000101","channel_id":"5","guild_id":"6","self_mute":true,"self_stream":true,"mute":true}"#,
      );
      let state = state_of(Some(me));
      assert_eq!(state.channel_id.as_deref(), Some("5"));
      assert_eq!(state.guild_id.as_deref(), Some("6"));
      assert!(state.self_mute && state.streaming && !state.self_deaf);
      let reply = state.reply();
      assert_eq!(reply["connected"], true);
      assert_eq!(reply["muted"], true);
      dispatch(r#"{"user_id":"900000000000000101","channel_id":null,"guild_id":"6"}"#);
      let state = state_of(Some(me));
      assert_eq!(state.channel_id, None);
      assert_eq!(state.guild_id, None);
      assert!(!state.streaming);
      assert_eq!(state.reply()["connected"], false);
   }

   #[test]
   fn ready_supplemental_seats_everyone_in_a_call() {
      guilds(
         r#"{"guilds":[{"id":"60","voice_states":[{"user_id":"900000000000000301","channel_id":"61","self_deaf":true},{"user_id":"900000000000000302","channel_id":"61","self_stream":true}]}]}"#,
      );
      let listed = participants("61");
      let listed = listed.as_array().unwrap();
      assert_eq!(listed.len(), 2);
      assert_eq!(listed[0]["user_id"], "900000000000000301");
      assert_eq!(listed[0]["deafened"], true);
      assert_eq!(listed[1]["streaming"], true);
      assert_eq!(state_of(Some(900_000_000_000_000_301)).guild_id.as_deref(), Some("60"));
   }

   #[test]
   fn ending_a_watched_stream_keeps_own_go_live() {
      let me = 900_000_000_000_000_401;
      sent(r#"{"op":4,"d":{"guild_id":"70","channel_id":"71","self_mute":false,"self_deaf":false}}"#, me);
      sent(r#"{"op":18,"d":{"type":"guild","guild_id":"70","channel_id":"71"}}"#, me);
      assert!(state_of(Some(me)).streaming);
      sent(r#"{"op":19,"d":{"stream_key":"guild:70:71:900000000000000402"}}"#, me);
      assert!(state_of(Some(me)).streaming, "another user's stream ended, not this one's");
      sent(r#"{"op":19,"d":{"stream_key":"guild:70:71:900000000000000401"}}"#, me);
      assert!(!state_of(Some(me)).streaming);
   }

   #[test]
   fn a_watch_waits_for_its_own_stream_watch() {
      let me = 900_000_000_000_000_501;
      let key = "call:81:900000000000000502";
      let expected = expect_watch(me, key);
      expected.starting().mark();
      std::thread::spawn(move || {
         std::thread::sleep(Duration::from_millis(20));
         sent(r#"{"op":20,"d":{"stream_key":"call:81:900000000000000503"}}"#, me);
         sent(r#"{"op":20,"d":{"stream_key":"call:81:900000000000000502"}}"#, me);
      });
      let deadline = std::time::Instant::now() + Duration::from_secs(5);
      assert!(expected.wait(deadline));
      // One from before the wait began, or another account's, doesn't count.
      let soon = std::time::Instant::now() + Duration::from_millis(30);
      let later = expect_watch(me, key);
      later.starting().mark();
      assert!(!later.wait(soon));
      let other = expect_watch(900_000_000_000_000_504, key);
      other.starting().mark();
      sent(r#"{"op":20,"d":{"stream_key":"call:81:900000000000000502"}}"#, me);
      assert!(!other.wait(std::time::Instant::now() + Duration::from_millis(30)));
   }

   #[test]
   fn two_watches_on_one_account_each_see_their_own() {
      let me = 900_000_000_000_000_511;
      let (x, y) = ("call:82:900000000000000512", "call:82:900000000000000513");
      let for_x = expect_watch(me, x);
      let for_y = expect_watch(me, y);
      for_x.starting().mark();
      for_y.starting().mark();
      // X's Stream Watch and then Y's go out before X's watch looks.
      sent(r#"{"op":20,"d":{"stream_key":"call:82:900000000000000512"}}"#, me);
      sent(r#"{"op":20,"d":{"stream_key":"call:82:900000000000000513"}}"#, me);
      let now = std::time::Instant::now();
      assert!(for_x.wait(now), "Y's Stream Watch must not erase X's");
      assert!(for_y.wait(now));
      // A finished wait is gone.
      let id = for_x.id;
      drop(for_x);
      assert!(!watches().pending.contains_key(&id));
   }

   #[test]
   fn watching_lasts_until_something_ends_it() {
      let (me, streamer) = (900_000_000_000_000_521, 900_000_000_000_000_522);
      let key = "guild:83:84:900000000000000522";
      sent(r#"{"op":4,"d":{"guild_id":"83","channel_id":"84"}}"#, me);
      dispatch(r#"{"user_id":"900000000000000522","channel_id":"84","guild_id":"83","self_stream":true}"#);
      assert!(!watching(me, key), "no Stream Watch went out yet");
      sent(r#"{"op":20,"d":{"stream_key":"guild:83:84:900000000000000522"}}"#, me);
      assert!(watching(me, key));
      assert!(!watching(900_000_000_000_000_523, key));
      // Closing it (op 19 with the streamer's key) ends it.
      sent(r#"{"op":19,"d":{"stream_key":"guild:83:84:900000000000000522"}}"#, me);
      assert!(!watching(me, key));
      // So does leaving the call.
      sent(r#"{"op":20,"d":{"stream_key":"guild:83:84:900000000000000522"}}"#, me);
      assert!(watching(me, key));
      sent(r#"{"op":4,"d":{"guild_id":"83","channel_id":"85"}}"#, me);
      sent(r#"{"op":4,"d":{"guild_id":"83","channel_id":"84"}}"#, me);
      assert!(!watching(me, key));
      // And the streamer stopping, even once they go live again.
      sent(r#"{"op":20,"d":{"stream_key":"guild:83:84:900000000000000522"}}"#, me);
      assert!(watching(me, key));
      dispatch(r#"{"user_id":"900000000000000522","channel_id":"84","guild_id":"83","self_stream":false}"#);
      assert!(!watching(me, key));
      dispatch(r#"{"user_id":"900000000000000522","channel_id":"84","guild_id":"83","self_stream":true}"#);
      assert!(!watching(me, key));
      assert!(state_of(Some(streamer)).streaming);
   }

   #[test]
   fn a_call_change_seen_anywhere_ends_its_watches() {
      let me = 900_000_000_000_000_531;
      let key = "guild:86:87:900000000000000532";
      let watch = r#"{"op":20,"d":{"stream_key":"guild:86:87:900000000000000532"}}"#;
      sent(r#"{"op":4,"d":{"guild_id":"86","channel_id":"87"}}"#, me);
      dispatch(r#"{"user_id":"900000000000000532","channel_id":"87","guild_id":"86","self_stream":true}"#);
      sent(watch, me);
      assert!(watching(me, key));
      // A moderator moves the viewer out and back, the streamer still live:
      // only Discord's dispatches say so, no op 4 of its own.
      dispatch(r#"{"user_id":"900000000000000531","channel_id":"88","guild_id":"86"}"#);
      dispatch(r#"{"user_id":"900000000000000531","channel_id":"87","guild_id":"86"}"#);
      assert!(!watching(me, key), "the move ended the watch");
      // A dispatch that keeps the call (a mute) ends nothing.
      sent(watch, me);
      dispatch(r#"{"user_id":"900000000000000531","channel_id":"87","guild_id":"86","self_mute":true}"#);
      assert!(watching(me, key));
      // A server's snapshot showing the viewer elsewhere ends it too.
      guild(r#"{"id":"86","voice_states":[{"user_id":"900000000000000531","channel_id":"89"}]}"#);
      assert!(!watching(me, key));
      // So does Discord closing the stream for the viewer.
      guild(r#"{"id":"86","voice_states":[{"user_id":"900000000000000531","channel_id":"87"}]}"#);
      sent(watch, me);
      assert!(watching(me, key));
      dispatched("STREAM_DELETE", Some(r#"{"stream_key":"guild:86:87:900000000000000532","reason":"stream_ended"}"#));
      assert!(!watching(me, key));
   }

   #[test]
   fn a_watch_counts_only_stream_watches_from_its_start() {
      let (me, streamer) = (900_000_000_000_000_541, "900000000000000542");
      let key = "guild:90:91:900000000000000542";
      let watch = r#"{"op":20,"d":{"stream_key":"guild:90:91:900000000000000542"}}"#;
      sent(r#"{"op":4,"d":{"guild_id":"90","channel_id":"91"}}"#, me);
      dispatch(&format!(r#"{{"user_id":"{streamer}","channel_id":"91","guild_id":"90","self_stream":true}}"#));
      let soon = || std::time::Instant::now() + Duration::from_millis(30);
      // Queued; meanwhile another action watches the same stream and closes it.
      let queued = expect_watch(me, key);
      sent(watch, me);
      sent(&watch.replace("\"op\":20", "\"op\":19"), me);
      // The UI thread starts it; its own Stream Watch never goes out.
      queued.starting().mark();
      assert!(!queued.wait(soon()), "the closed earlier watch is not this one");
      assert!(!queued.repeat());
      // Opened again before it starts: then it is a repeat.
      let queued = expect_watch(me, key);
      sent(watch, me);
      queued.starting().mark();
      assert!(queued.repeat());
      assert!(!queued.wait(soon()));
   }

   #[test]
   fn a_stream_watch_accepted_late_never_counts() {
      let me = 900_000_000_000_000_551;
      let key = "call:92:900000000000000552";
      let watch = r#"{"op":20,"d":{"stream_key":"call:92:900000000000000552"}}"#;
      // Accepted after the command's deadline (the UI thread's grace).
      let late = expect_watch(me, key);
      late.starting().mark();
      let deadline = std::time::Instant::now();
      std::thread::sleep(Duration::from_millis(5));
      sent(watch, me);
      assert!(!late.wait(deadline));
      // Accepted in time, but the waiter only looks after the deadline.
      let on_time = expect_watch(me, key);
      on_time.starting().mark();
      sent(watch, me);
      let deadline = std::time::Instant::now();
      std::thread::sleep(Duration::from_millis(5));
      assert!(on_time.wait(deadline));
   }

   #[test]
   fn a_frame_is_read_whole_before_it_goes_out() {
      assert_eq!(
         read_sent(r#"{"op":20,"d":{"stream_key":"call:1:2"}}"#),
         Some(Sent::StreamWatch("call:1:2".to_owned()))
      );
      assert_eq!(read_sent(r#"{"op":19,"d":{}}"#), Some(Sent::StreamEnd(None)));
      assert_eq!(read_sent(r#"{"op":20,"d":{}}"#), None);
      assert_eq!(read_sent(r#"{"op":1,"d":4}"#), None);
   }

   #[test]
   fn waits_end_on_a_change() {
      let me = 900_000_000_000_000_201;
      let before = state_of(Some(me));
      std::thread::spawn(move || {
         std::thread::sleep(Duration::from_millis(20));
         dispatch(r#"{"user_id":"900000000000000201","channel_id":"7","guild_id":null,"self_deaf":true}"#);
      });
      let deadline = std::time::Instant::now() + Duration::from_secs(5);
      let now = wait_user_change(me, &before, deadline).expect("a change within 5 s");
      assert!(now.self_deaf);
   }
}
