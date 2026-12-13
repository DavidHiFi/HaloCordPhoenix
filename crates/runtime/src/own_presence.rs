//! Each account's own presence, for clients without libdiscord's
//! `get_local_presence` command (Discord 2.0.101321 removed the command
//! layer).
//!
//! Taken from what the client itself sends: the presence inside its Identify
//! (op 2) and each Presence Update (op 3), exactly as they go out, plugins'
//! changes included. Neither names the account, so the platform tells which
//! account a gateway socket speaks for by the credential its Identify or
//! Resume carries ([`credential`]) and hands each frame over with that
//! account; a socket it can't tell is not counted. Nothing but the presence
//! is kept from an Identify.

use std::{
   collections::BTreeMap,
   sync::{
      Mutex,
      PoisonError,
   },
};

use serde::Deserialize;
use serde_json::{
   Value,
   json,
};

/// What a presence answer holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence {
   pub status:     String,
   pub activities: Vec<Value>,
   pub afk:        bool,
   pub since:      Option<u64>,
}

impl Presence {
   /// The reply `get_local_presence` gave, as plugins read it (`status`).
   #[must_use]
   pub fn reply(&self) -> Value {
      json!({
         "status": self.status,
         "activities": self.activities,
         "afk": self.afk,
         "since": self.since,
      })
   }

   fn of(value: &Value) -> Option<Self> {
      let status = value.get("status")?.as_str()?.to_owned();
      Some(Self {
         status,
         activities: value
            .get("activities")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
         afk: value.get("afk").and_then(Value::as_bool).unwrap_or(false),
         since: value.get("since").and_then(Value::as_u64).filter(|since| *since > 0),
      })
   }
}

/// Sent presences by account.
static SENT: Mutex<BTreeMap<u64, Presence>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
struct Frame {
   op: u32,
   d:  Option<Value>,
}

/// Whether `frame_json` may be one [`sent`] takes. Cheap: most frames are
/// heartbeats.
#[must_use]
pub fn wants(frame_json: &str) -> bool {
   ["\"op\":3,", "\"op\":3}", "\"op\":2,", "\"op\":2}"]
      .iter()
      .any(|needle| frame_json.contains(needle))
}

/// Takes the presence a frame the client sent as `frame_json` carries, for
/// `me`, the account whose socket sent it.
pub fn sent(frame_json: &str, me: u64) {
   if !wants(frame_json) {
      return;
   }
   let Ok(Frame { op, d: Some(d) }) = serde_json::from_str::<Frame>(frame_json) else {
      return;
   };
   let presence = match op {
      2 => d.get("presence").and_then(Presence::of),
      3 => Presence::of(&d),
      _ => None,
   };
   if let Some(presence) = presence {
      SENT.lock().unwrap_or_else(PoisonError::into_inner).insert(me, presence);
   }
}

/// The credential an Identify (op 2) or Resume (op 6) carries, which names
/// the account the socket speaks for; `None` for any other frame. The caller
/// compares it and keeps nothing of it.
#[must_use]
pub fn credential(frame_json: &str) -> Option<String> {
   if !["\"op\":2,", "\"op\":2}", "\"op\":6,", "\"op\":6}"]
      .iter()
      .any(|needle| frame_json.contains(needle))
   {
      return None;
   }
   let Ok(Frame { op: 2 | 6, d: Some(d) }) = serde_json::from_str::<Frame>(frame_json) else {
      return None;
   };
   d.get("token").and_then(Value::as_str).map(str::to_owned)
}

/// `user`'s own presence as last sent; `None` before one was seen.
#[must_use]
pub fn of(user: u64) -> Option<Presence> {
   SENT.lock()
      .unwrap_or_else(PoisonError::into_inner)
      .get(&user)
      .cloned()
}

/// `user`'s last sent activity that names an application, with that id.
#[must_use]
pub fn application_activity(user: u64) -> Option<(u64, Value)> {
   let sent = SENT.lock().unwrap_or_else(PoisonError::into_inner);
   sent.get(&user)?.activities.iter().find_map(|activity| {
      let id = match activity.get("application_id")? {
         Value::String(id) => id.parse().ok()?,
         Value::Number(id) => id.as_u64()?,
         _ => return None,
      };
      Some((id, activity.clone()))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn identify_and_updates_count_for_who_sent_them() {
      let (me, other) = (900_000_000_000_000_501, 900_000_000_000_000_502);
      sent(
         r#"{"op":2,"d":{"token":"made-up","presence":{"status":"idle","since":0,"activities":[],"afk":false}}}"#,
         me,
      );
      assert_eq!(of(me).unwrap().status, "idle");
      sent(
         r#"{"op":3,"d":{"status":"dnd","since":0,"activities":[{"name":"x","type":0,"application_id":"77"}],"afk":true}}"#,
         me,
      );
      let presence = of(me).unwrap();
      assert_eq!(presence.status, "dnd");
      assert!(presence.afk);
      assert_eq!(presence.reply()["status"], "dnd");
      assert_eq!(application_activity(me).map(|(id, _)| id), Some(77));
      assert_eq!(application_activity(other), None);
      // Heartbeats and voice frames are not presences.
      sent(r#"{"op":1,"d":5}"#, me);
      sent(r#"{"op":4,"d":{"status":"online"}}"#, me);
      assert_eq!(of(me).unwrap().status, "dnd");
   }

   #[test]
   fn only_identify_and_resume_name_a_credential() {
      assert_eq!(credential(r#"{"op":2,"d":{"token":"made-up","presence":{}}}"#).as_deref(), Some("made-up"));
      assert_eq!(credential(r#"{"op":6,"d":{"token":"made-up","seq":1}}"#).as_deref(), Some("made-up"));
      assert_eq!(credential(r#"{"op":3,"d":{"token":"made-up"}}"#), None);
      assert_eq!(credential(r#"{"op":20,"d":{"token":"made-up"}}"#), None);
   }
}
