use std::collections::{
   HashMap,
   HashSet,
};
use std::fmt::Write as _;

/// A string as a JSON string, quotes included.
#[must_use]
pub fn quoted(value: &str) -> String {
   let mut out = String::from("\"");
   for ch in value.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if c.is_control() => {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
         },
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// Counts voice joins per person and says when the count reaches the limit.
#[derive(Default)]
pub struct Tracker {
   counts:  HashMap<u64, (u32, u64)>,
   banned:  HashSet<u64>,
   last_ban_ms: u64,
}

impl Tracker {
   pub fn new() -> Self {
      Self { counts: HashMap::new(), banned: HashSet::new(), last_ban_ms: 0 }
   }

   /// Records one join to `channel` at `now_ms`. True when this join reaches
   /// `threshold` inside the reset window and the person was not banned yet.
   /// The window starts at the first join and restarts after `reset_ms`.
   pub fn on_join(&mut self, user: u64, now_ms: u64, threshold: u32, reset_ms: u64) -> bool {
      if self.banned.contains(&user) {
         return false;
      }
      let entry = self.counts.entry(user).or_insert((0, now_ms));
      if entry.0 > 0 && now_ms.saturating_sub(entry.1) > reset_ms {
         *entry = (0, now_ms);
      }
      entry.0 = entry.0.saturating_add(1);
      if entry.0 >= threshold.max(1) {
         self.banned.insert(user);
         self.last_ban_ms = now_ms;
         true
      } else {
         false
      }
   }

   /// Milliseconds to wait before the next ban may be posted.
   #[must_use]
   pub fn ban_wait_ms(&self, now_ms: u64) -> u64 {
      2_000u64.saturating_sub(now_ms.saturating_sub(self.last_ban_ms))
   }
}

/// The ban command message body, as the original posts it.
#[must_use]
pub fn ban_body(command: &str, user: u64) -> String {
   format!("{} {user}", command.trim())
}

/// Seconds a setting holds, clamped to a sane range, in milliseconds.
#[must_use]
pub fn seconds_ms(seconds: f64, low: f64, high: f64) -> u64 {
   if seconds.is_finite() {
      let ms = seconds.clamp(low, high) * 1000.0;
      ms as u64
   } else {
      0
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Tracker,
      ban_body,
      seconds_ms,
   };

   #[test]
   fn bans_at_threshold_once() {
      let mut tracker = Tracker::default();
      assert!(!tracker.on_join(7, 0, 3, 60_000));
      assert!(!tracker.on_join(7, 1_000, 3, 60_000));
      assert!(tracker.on_join(7, 2_000, 3, 60_000));
      assert!(!tracker.on_join(7, 3_000, 3, 60_000));
   }

   #[test]
   fn window_expiry_restarts_the_count() {
      let mut tracker = Tracker::default();
      assert!(!tracker.on_join(7, 0, 3, 10_000));
      assert!(!tracker.on_join(7, 1_000, 3, 10_000));
      assert!(!tracker.on_join(7, 50_000, 3, 10_000));
      assert!(!tracker.on_join(7, 51_000, 3, 10_000));
      assert!(tracker.on_join(7, 52_000, 3, 10_000));
   }

   #[test]
   fn people_are_counted_separately() {
      let mut tracker = Tracker::default();
      assert!(!tracker.on_join(7, 0, 2, 60_000));
      assert!(!tracker.on_join(8, 0, 2, 60_000));
      assert!(tracker.on_join(8, 100, 2, 60_000));
      assert!(tracker.on_join(7, 100, 2, 60_000));
   }

   #[test]
   fn ban_message_shape() {
      assert_eq!(ban_body("!voice-ban", 42), "!voice-ban 42");
      assert_eq!(ban_body(" !vb ", 42), "!vb 42");
   }

   #[test]
   fn seconds_clamp() {
      assert_eq!(seconds_ms(1.5, 0.0, 30.0), 1_500);
      assert_eq!(seconds_ms(99.0, 0.0, 30.0), 30_000);
      assert_eq!(seconds_ms(f64::NAN, 0.0, 30.0), 0);
   }
}
