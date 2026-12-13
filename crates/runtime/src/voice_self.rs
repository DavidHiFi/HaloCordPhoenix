//! Each signed-in account's own voice state, kept from the gateway for clients
//! without libdiscord's `voice_state` command (Discord 2.0.101321 removed the
//! command layer).
//!
//! Two sources: the Voice State Update frames (op 4) the client itself sends
//! when it joins, leaves, mutes or deafens, which carry its intent at once,
//! and Discord's `VOICE_STATE_UPDATE` dispatches about an account, which also
//! carry the server's own mute and the Go Live flag. Op 4 has no user id, so
//! it counts for the account in front, the one whose window acts. The reply
//! has the command's shape: `channel_id` and `guild_id` (null outside a call),
//! `self_mute`, `self_deaf`, `self_video`, `streaming`, `mute`, `deaf` and
//! `suppress`.

use std::{
   collections::BTreeMap,
   sync::{
      Condvar,
      Mutex,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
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

/// By user id. Each change bumps the generation and wakes [`wait_change`].
static STATES: Mutex<(u64, BTreeMap<u64, OwnVoice>)> = Mutex::new((0, BTreeMap::new()));
static CHANGED: Condvar = Condvar::new();

#[derive(Deserialize)]
struct Dispatch {
   user_id:    String,
   channel_id: Option<String>,
   guild_id:   Option<String>,
   #[serde(default)]
   self_mute:  bool,
   #[serde(default)]
   self_deaf:  bool,
   #[serde(default)]
   self_video: bool,
   #[serde(default)]
   self_stream: bool,
   #[serde(default)]
   mute:       bool,
   #[serde(default)]
   deaf:       bool,
   #[serde(default)]
   suppress:   bool,
}

#[derive(Deserialize)]
struct Frame {
   op: u32,
   d:  Option<serde_json::Value>,
}

/// The account in front, whose window sends op 4. The platform may read a
/// file to tell, so it is asked at most every [`FRONT_FOR`].
fn front() -> Option<u64> {
   let mut held = FRONT.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some((at, front)) = *held
      && at.elapsed() < FRONT_FOR
   {
      return front;
   }
   let front = match crate::platform()?.front_account() {
      crate::account::FrontAccount::User(id) => Some(id),
      _ => None,
   };
   *held = Some((Instant::now(), front));
   front
}

static FRONT: Mutex<Option<(Instant, Option<u64>)>> = Mutex::new(None);
const FRONT_FOR: Duration = Duration::from_secs(2);

fn change(user: u64, apply: impl FnOnce(&mut OwnVoice)) {
   let mut states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
   let state = states.1.entry(user).or_default();
   let before = state.clone();
   apply(state);
   if *state != before {
      states.0 += 1;
      CHANGED.notify_all();
   }
}

/// Takes a `VOICE_STATE_UPDATE` dispatch's `json` when it is about `me`, or
/// about the account in front when `me` is `None`.
pub fn dispatch(json: &str, me: Option<u64>) {
   // Other people's states outnumber ours by far: skip them unparsed.
   let Some(me) = me.or_else(front) else {
      return;
   };
   if !json.contains(&me.to_string()) {
      return;
   }
   let Ok(update) = serde_json::from_str::<Dispatch>(json) else {
      return;
   };
   if update.user_id.parse() != Ok(me) {
      return;
   }
   change(me, |state| {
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

/// Takes a frame the client sends: its own Voice State Update (op 4), and
/// Go Live's start (op 18) and end (op 19).
pub fn sent(frame_json: &str) {
   // Cheap: most frames are heartbeats and presence.
   let op = ["\"op\":4,", "\"op\":4}", "\"op\":18", "\"op\":19"]
      .iter()
      .any(|needle| frame_json.contains(needle));
   if !op {
      return;
   }
   let Ok(Frame { op, d: Some(d) }) = serde_json::from_str::<Frame>(frame_json) else {
      return;
   };
   let Some(me) = front() else {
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
      19 => change(me, |state| state.streaming = false),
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

/// The generation [`wait_change`] waits past.
#[must_use]
pub fn generation() -> u64 {
   STATES.lock().unwrap_or_else(PoisonError::into_inner).0
}

/// Waits up to `wait` for a change after generation `seen`; whether one came.
#[must_use]
pub fn wait_change(seen: u64, wait: Duration) -> bool {
   let states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
   let (states, _) = CHANGED
      .wait_timeout_while(states, wait, |states| states.0 == seen)
      .unwrap_or_else(PoisonError::into_inner);
   states.0 != seen
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_dispatch_counts_only_for_its_own_user() {
      let me = 900_000_000_000_000_101;
      dispatch(
         r#"{"user_id":"900000000000000102","channel_id":"5","guild_id":"6","self_mute":true}"#,
         Some(me),
      );
      assert_eq!(state_of(Some(me)), OwnVoice::default());
      dispatch(
         r#"{"user_id":"900000000000000101","channel_id":"5","guild_id":"6","self_mute":true,"self_stream":true,"mute":false}"#,
         Some(me),
      );
      let state = state_of(Some(me));
      assert_eq!(state.channel_id.as_deref(), Some("5"));
      assert_eq!(state.guild_id.as_deref(), Some("6"));
      assert!(state.self_mute && state.streaming && !state.self_deaf);
      dispatch(r#"{"user_id":"900000000000000101","channel_id":null,"guild_id":"6"}"#, Some(me));
      let state = state_of(Some(me));
      assert_eq!(state.channel_id, None);
      assert_eq!(state.guild_id, None);
      assert!(!state.streaming);
   }

   #[test]
   fn waits_end_on_a_change() {
      let seen = generation();
      let me = 900_000_000_000_000_201;
      std::thread::spawn(move || {
         std::thread::sleep(Duration::from_millis(20));
         dispatch(
            r#"{"user_id":"900000000000000201","channel_id":"7","guild_id":null,"self_deaf":true}"#,
            Some(me),
         );
      });
      let mut seen = seen;
      while !state_of(Some(me)).self_deaf {
         assert!(wait_change(seen, Duration::from_secs(5)), "no change in 5 s");
         seen = generation();
      }
   }
}
