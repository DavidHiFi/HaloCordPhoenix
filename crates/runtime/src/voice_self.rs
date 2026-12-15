//! Voice states kept from the gateway for clients without libdiscord's
//! `voice_state` command (Discord 2.0.101321 removed the command layer).
//!
//! Two sources: the Voice State Update frames (op 4) the client itself sends
//! when it joins, leaves, mutes or deafens, which carry its intent at once,
//! and Discord's `VOICE_STATE_UPDATE` dispatches, kept for every user by id,
//! which also carry the server's mute and the Go Live flag. Op 4 has no user
//! id, so it counts for the account in front at the moment it is sent, the
//! one whose window acts. The reply has the command's shape: `channel_id` and
//! `guild_id` (null outside a call), `connected`, `self_mute`, `self_deaf`,
//! `self_video`, `streaming`, `mute` and `muted` (the server's), `deaf` and
//! `suppress`. libdiscord's `muted` also counted the input device's own mute
//! switch; nothing in the gateway carries that, so here it is the server's
//! mute alone.

use std::{
   collections::BTreeMap,
   sync::{
      Condvar,
      Mutex,
      PoisonError,
   },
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

fn change(user: u64, apply: impl FnOnce(&mut OwnVoice)) {
   let mut states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
   let state = states.1.entry(user).or_default();
   let before = state.clone();
   apply(state);
   if *state != before {
      states.0 += 1;
      CHANGED.notify_all();
   }
   if states.1.len() > KEPT_USERS {
      states.1.retain(|_, state| state.channel_id.is_some());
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

/// Whether `frame_json` may be one [`sent`] takes. Cheap: most frames are
/// heartbeats and presence.
#[must_use]
pub fn wants(frame_json: &str) -> bool {
   ["\"op\":4,", "\"op\":4}", "\"op\":18", "\"op\":19", "\"op\":20"]
      .iter()
      .any(|needle| frame_json.contains(needle))
}

/// The user a stream key names, its last part (`guild:<server>:<channel>:<user>`
/// or `call:<channel>:<user>`).
fn streamer(key: &str) -> Option<u64> {
   key.rsplit(':').next()?.parse().ok()
}

/// A count of all Stream Watch asks, and by account the last key it asked
/// for with the count then.
type Watches = (u64, BTreeMap<u64, (u64, String)>);

/// Each account's Stream Watch asks (op 20) as they went out.
static WATCHES: Mutex<Watches> = Mutex::new((0, BTreeMap::new()));
static WATCHED: Condvar = Condvar::new();

fn asked_to_watch(user: u64, key: String) {
   {
      let mut watches = WATCHES.lock().unwrap_or_else(PoisonError::into_inner);
      watches.0 += 1;
      let count = watches.0;
      watches.1.insert(user, (count, key));
   }
   WATCHED.notify_all();
}

/// The count of Stream Watch asks so far, for [`wait_watch`].
#[must_use]
pub fn watch_asks() -> u64 {
   WATCHES.lock().unwrap_or_else(PoisonError::into_inner).0
}

/// Waits until `deadline` for `user`'s own Stream Watch for `key` after ask
/// `after` (from [`watch_asks`]); whether it went out.
#[must_use]
pub fn wait_watch(user: u64, key: &str, after: u64, deadline: std::time::Instant) -> bool {
   let mut watches = WATCHES.lock().unwrap_or_else(PoisonError::into_inner);
   loop {
      if watches
         .1
         .get(&user)
         .is_some_and(|(count, asked)| *count > after && asked == key)
      {
         return true;
      }
      let left = deadline.saturating_duration_since(std::time::Instant::now());
      if left.is_zero() {
         return false;
      }
      watches = WATCHED
         .wait_timeout(watches, left)
         .unwrap_or_else(PoisonError::into_inner)
         .0;
   }
}

/// Takes a frame the client sent as `frame_json`, exactly as it went out.
///
/// `me` is the account in front when the client handed the frame over,
/// before any send hook ran. Taken: its own Voice State Update (op 4), Go
/// Live's start (op 18) and end (op 19, which also ends watching someone
/// else's stream: that one names the other user), and Stream Watch (op 20).
pub fn sent(frame_json: &str, me: u64) {
   if !wants(frame_json) {
      return;
   }
   let Ok(Frame { op, d: Some(d) }) = serde_json::from_str::<Frame>(frame_json) else {
      return;
   };
   let text = |key: &str| d.get(key).and_then(serde_json::Value::as_str).map(str::to_owned);
   let flag = |key: &str| d.get(key).and_then(serde_json::Value::as_bool);
   match op {
      4 => {
         change(me, |state| {
            let channel = text("channel_id");
            if channel != state.channel_id {
               state.streaming = false;
               state.mute = false;
               state.deaf = false;
               state.suppress = false;
            }
            state.guild_id = if channel.is_some() { text("guild_id") } else { None };
            state.channel_id = channel;
            if let Some(value) = flag("self_mute") {
               state.self_mute = value;
            }
            if let Some(value) = flag("self_deaf") {
               state.self_deaf = value;
            }
            if let Some(value) = flag("self_video") {
               state.self_video = value;
            }
         });
      },
      18 => change(me, |state| state.streaming = state.channel_id.is_some()),
      19 if text("stream_key").is_none_or(|key| streamer(&key) == Some(me)) => {
         change(me, |state| state.streaming = false);
      },
      20 => {
         if let Some(key) = text("stream_key") {
            asked_to_watch(me, key);
         }
      },
      _ => {},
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
   fn a_watch_ask_is_seen_after_the_count_taken() {
      let me = 900_000_000_000_000_501;
      let key = "call:81:900000000000000502";
      let before = watch_asks();
      std::thread::spawn(move || {
         std::thread::sleep(Duration::from_millis(20));
         sent(r#"{"op":20,"d":{"stream_key":"call:81:900000000000000503"}}"#, me);
         sent(r#"{"op":20,"d":{"stream_key":"call:81:900000000000000502"}}"#, me);
      });
      let deadline = std::time::Instant::now() + Duration::from_secs(5);
      assert!(wait_watch(me, key, before, deadline));
      // An ask from before the count, or another account's, doesn't count.
      let now = watch_asks();
      let soon = std::time::Instant::now() + Duration::from_millis(30);
      assert!(!wait_watch(me, key, now, soon));
      assert!(!wait_watch(900_000_000_000_000_504, key, before, soon));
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
