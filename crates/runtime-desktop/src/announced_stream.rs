//! `announce_stream {guild_id?, channel_id}` and
//! `end_announced_stream {guild_id?, channel_id, user_id}` for plugins
//! (hc-fake-voice's fake stream).
//!
//! The client's own `start_stream` shares a real screen. HaloCord's fake
//! stream only tells the gateway a stream started (op 18) and ended (op 19),
//! with nothing captured. The gateway socket is Discord's to write, so an ask
//! waits here for the next voice state (op 4) sent for its channel and goes
//! out in that frame's place. The plugin asks, then switches mute and back:
//! the first switch carries the ask and the second restores the voice state.

use std::{
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use serde::Deserialize;
use serde_json::{
   Value,
   json,
};

use crate::client_commands::Error;

/// A gateway frame and the voice channel whose next voice state it replaces.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
   channel: String,
   frame:   String,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Command {
   #[serde(rename = "announce_stream")]
   Announce {
      guild_id:   Option<String>,
      channel_id: String,
   },
   #[serde(rename = "end_announced_stream")]
   End {
      guild_id:   Option<String>,
      channel_id: String,
      user_id:    String,
   },
}

/// Parses `request` as one of this module's commands. `None` when it is
/// another's; `Some(Err(_))` when it is malformed, so Discord never gets a
/// name it does not know.
#[must_use]
pub fn parse(request: &str) -> Option<Result<Request, Error>> {
   #[derive(Deserialize)]
   struct Kind {
      #[serde(rename = "type")]
      kind: String,
   }
   let kind = serde_json::from_str::<Kind>(request).ok()?.kind;
   if kind != "announce_stream" && kind != "end_announced_stream" {
      return None;
   }
   Some(
      serde_json::from_str::<Command>(request)
         .ok()
         .and_then(frame_of)
         .ok_or(Error::Unavailable),
   )
}

fn frame_of(command: Command) -> Option<Request> {
   let (channel, frame) = match command {
      Command::Announce {
         guild_id,
         channel_id,
      } => {
         if !(guild_id.as_deref().is_none_or(snowflake) && snowflake(&channel_id)) {
            return None;
         }
         let kind = if guild_id.is_some() { "guild" } else { "call" };
         let frame = json!({ "op": 18, "d": {
            "type": kind,
            "guild_id": guild_id,
            "channel_id": channel_id,
            "preferred_region": null,
         }});
         (channel_id, frame)
      },
      Command::End {
         guild_id,
         channel_id,
         user_id,
      } => {
         if !(guild_id.as_deref().is_none_or(snowflake)
            && snowflake(&channel_id)
            && snowflake(&user_id))
         {
            return None;
         }
         let key = guild_id.map_or_else(
            || format!("call:{channel_id}:{user_id}"),
            |guild| format!("guild:{guild}:{channel_id}:{user_id}"),
         );
         (channel_id, json!({ "op": 19, "d": { "stream_key": key } }))
      },
   };
   Some(Request {
      channel,
      frame: frame.to_string(),
   })
}

fn snowflake(id: &str) -> bool {
   (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// How long an ask waits for its voice state. The plugin switches mute right
/// after asking, so an older ask must not replace a switch made by hand.
const ASK_LIFE: Duration = Duration::from_secs(5);

struct Pending {
   asked: Request,
   at:    Instant,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
/// Whether [`PENDING`] holds an ask, so every other frame costs one load.
static WAITING: AtomicBool = AtomicBool::new(false);

/// Holds `asked` for the next voice state and answers as a command reply
/// would. A later ask replaces one still waiting.
pub fn set(asked: Request) -> Result<String, Error> {
   let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
   *pending = Some(Pending {
      asked,
      at: Instant::now(),
   });
   WAITING.store(true, Ordering::Release);
   Ok("{}".to_owned())
}

/// The frame to send in place of `text`, when `text` is the voice state an
/// ask waits for.
pub fn take(text: &str) -> Option<String> {
   if !WAITING.load(Ordering::Acquire) {
      return None;
   }
   let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
   let frame = taken(&mut pending, text, Instant::now());
   WAITING.store(pending.is_some(), Ordering::Release);
   drop(pending);
   if frame.is_some() {
      log::info!("announced stream: sent in place of a voice state");
   }
   frame
}

fn taken(pending: &mut Option<Pending>, text: &str, now: Instant) -> Option<String> {
   let held = pending.as_ref()?;
   if now.saturating_duration_since(held.at) > ASK_LIFE {
      *pending = None;
      return None;
   }
   if voice_channel(text)? != held.asked.channel {
      return None;
   }
   pending.take().map(|held| held.asked.frame)
}

/// The channel of an op 4 frame that is in one.
fn voice_channel(text: &str) -> Option<String> {
   let frame = serde_json::from_str::<Value>(text).ok()?;
   if frame.get("op")?.as_u64()? != 4 {
      return None;
   }
   match frame.get("d")?.get("channel_id")? {
      Value::String(id) => Some(id.clone()),
      Value::Number(id) => Some(id.to_string()),
      _ => None,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const STATE: &str =
      r#"{"op":4,"d":{"guild_id":"1","channel_id":"22","self_mute":true,"self_deaf":false}}"#;

   fn ok(request: &str) -> Request {
      parse(request).expect("ours").expect("well formed")
   }

   fn value(request: &Request) -> Value {
      serde_json::from_str(&request.frame).expect("a frame is JSON")
   }

   #[test]
   fn announces_in_a_server_and_in_a_call() {
      let guild = ok(r#"{"type":"announce_stream","guild_id":"1","channel_id":"22"}"#);
      assert_eq!(guild.channel, "22");
      assert_eq!(
         value(&guild),
         json!({"op":18,"d":{"type":"guild","guild_id":"1","channel_id":"22","preferred_region":null}})
      );
      let call = ok(r#"{"type":"announce_stream","guild_id":null,"channel_id":"22"}"#);
      assert_eq!(value(&call)["d"]["type"], "call");
      assert_eq!(value(&call)["d"]["guild_id"], Value::Null);
   }

   #[test]
   fn ends_by_the_streams_key() {
      let guild =
         ok(r#"{"type":"end_announced_stream","guild_id":"1","channel_id":"22","user_id":"3"}"#);
      assert_eq!(
         value(&guild),
         json!({"op":19,"d":{"stream_key":"guild:1:22:3"}})
      );
      let call = ok(r#"{"type":"end_announced_stream","channel_id":"22","user_id":"3"}"#);
      assert_eq!(value(&call)["d"]["stream_key"], "call:22:3");
   }

   #[test]
   fn other_commands_pass_and_malformed_asks_refuse() {
      assert!(parse(r#"{"type":"start_stream"}"#).is_none());
      assert!(parse("not json").is_none());
      for request in [
         r#"{"type":"announce_stream"}"#,
         r#"{"type":"announce_stream","channel_id":"x"}"#,
         r#"{"type":"announce_stream","guild_id":"1:2","channel_id":"22"}"#,
         r#"{"type":"end_announced_stream","channel_id":"22","user_id":""}"#,
      ] {
         assert!(
            matches!(parse(request), Some(Err(Error::Unavailable))),
            "{request}"
         );
      }
   }

   fn pending(at: Instant) -> Option<Pending> {
      Some(Pending {
         asked: ok(r#"{"type":"announce_stream","guild_id":"1","channel_id":"22"}"#),
         at,
      })
   }

   #[test]
   fn only_the_channels_next_voice_state_carries_the_ask() {
      let now = Instant::now();
      let mut held = pending(now);
      for other in [
         r#"{"op":1,"d":5}"#,
         r#"{"op":4,"d":{"channel_id":null}}"#,
         r#"{"op":4,"d":{"channel_id":"23"}}"#,
      ] {
         assert_eq!(taken(&mut held, other, now), None);
         assert!(held.is_some(), "{other}");
      }
      assert!(taken(&mut held, STATE, now).is_some_and(|frame| frame.contains("18")));
      assert_eq!(taken(&mut held, STATE, now), None, "sent once");
   }

   #[test]
   fn an_old_ask_is_dropped() {
      let now = Instant::now();
      let mut held = pending(now);
      let late = now + ASK_LIFE + Duration::from_secs(1);
      assert_eq!(taken(&mut held, STATE, late), None);
      assert!(held.is_none());
   }
}
