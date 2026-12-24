//! Self Destruct's timing, kept apart so it tests without the host.

use std::collections::HashMap;

/// The longest wait, one hour, since the host sleeps at most that long.
pub const MAX_SECS: u64 = 3600;
/// How long after pressing send a new message of yours still counts as that send.
pub const MATCH_MS: u64 = 30_000;

/// What stands in for a deleted message.
pub const MARKER: &str = "\u{2093}";
/// Discord's "send without a notification" message flag.
const SILENT: u32 = 1 << 12;

/// The stand-in, carrying the deleted message's id as its nonce, so loggers that match by nonce
/// log it and not the original.
#[must_use]
pub fn marker_body(original: u64) -> String {
   format!(r#"{{"content":"{MARKER}","nonce":"{original}","flags":{SILENT},"tts":false}}"#)
}

/// The wait in milliseconds, from the slider's seconds.
pub fn wait_ms(secs: f64) -> u64 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let secs = secs.clamp(1.0, MAX_SECS as f64) as u64;
   secs * 1000
}

/// What the countdown says with `left_ms` to go: `42s`, or `2:05` from a minute up.
pub fn left(left_ms: u64) -> String {
   let secs = left_ms.div_ceil(1000);
   if secs >= 60 { format!("{}:{:02}", secs / 60, secs % 60) } else { format!("{secs}s") }
}

#[derive(Default)]
pub struct Timers {
   /// Channel id to when you last pressed send there while on.
   sends: HashMap<u64, u64>,
   /// Message id to (channel, when it goes).
   due:   HashMap<u64, (u64, u64)>,
}

impl Timers {
   pub fn sent(&mut self, channel: u64, now: u64) {
      self.sends.insert(channel, now);
   }

   /// Takes a new message of yours; true when it came from a send made while on.
   pub fn arrived(&mut self, id: u64, channel: u64, now: u64, wait: u64) -> bool {
      match self.sends.get(&channel) {
         Some(at) if now.saturating_sub(*at) <= MATCH_MS => {
            self.due.insert(id, (channel, now + wait));
            true
         },
         _ => false,
      }
   }

   pub fn due(&self, id: u64) -> Option<(u64, u64)> {
      self.due.get(&id).copied()
   }

   pub fn cancel(&mut self, id: u64) -> bool {
      self.due.remove(&id).is_some()
   }

   pub fn any(&self) -> bool {
      !self.due.is_empty()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn stand_in_carries_the_original() {
      assert_eq!(marker_body(7), "{\"content\":\"\u{2093}\",\"nonce\":\"7\",\"flags\":4096,\"tts\":false}");
   }

   #[test]
   fn countdown_text() {
      assert_eq!(left(42_000), "42s");
      assert_eq!(left(41_001), "42s");
      assert_eq!(left(125_000), "2:05");
   }

   #[test]
   fn wait_is_clamped() {
      assert_eq!(wait_ms(0.0), 1000);
      assert_eq!(wait_ms(30.0), 30_000);
      assert_eq!(wait_ms(99_999.0), 3_600_000);
   }

   #[test]
   fn only_messages_from_a_send_while_on() {
      let mut timers = Timers::default();
      assert!(!timers.arrived(1, 10, 1000, 5000));
      timers.sent(10, 2000);
      assert!(timers.arrived(2, 10, 2500, 5000));
      assert_eq!(timers.due(2), Some((10, 7500)));
      assert!(!timers.arrived(3, 11, 2500, 5000));
      assert!(!timers.arrived(4, 10, 2000 + MATCH_MS + 1, 5000));
   }

   #[test]
   fn cancel_stops_one() {
      let mut timers = Timers::default();
      timers.sent(10, 0);
      timers.arrived(2, 10, 1, 5000);
      assert!(timers.cancel(2));
      assert!(!timers.cancel(2));
      assert!(!timers.any());
   }
}
