use std::collections::HashSet;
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

/// People allowed to post voice ban commands, saved one id per line.
#[derive(Default)]
pub struct Allowed {
   ids: HashSet<u64>,
}

impl Allowed {
   #[must_use]
   pub fn has(&self, user: u64) -> bool {
      self.ids.contains(&user)
   }

   /// One id per line, sorted, so the saved text is steady.
   #[must_use]
   pub fn encode(&self) -> String {
      let mut ids: Vec<u64> = self.ids.iter().copied().collect();
      ids.sort_unstable();
      ids.iter().map(|id| id.to_string()).collect::<Vec<_>>().join("\n")
   }

   /// Reads saved ids back. Bad lines are skipped.
   #[must_use]
   pub fn decode(text: &str) -> Self {
      let mut allowed = Self::default();
      for line in text.lines() {
         if let Ok(id) = line.trim().parse() {
            allowed.ids.insert(id);
         }
      }
      allowed
   }

   /// Toggles one person. True when now allowed.
   pub fn toggle(&mut self, user: u64) -> bool {
      if self.ids.remove(&user) {
         false
      } else {
         self.ids.insert(user);
         true
      }
   }
}

/// The ban target named after the prefix, as a user id. A mention form like
/// <@123> counts too. The count chars are 17 to 19 digits, like Discord ids.
#[must_use]
pub fn target(content: &str, prefix: &str) -> Option<u64> {
   let rest = content.trim().strip_prefix(prefix.trim())?;
   let word = rest.split_whitespace().next()?;
   let cleaned: String = word.chars().filter(|c| c.is_ascii_digit()).collect();
   if (17..=19).contains(&cleaned.len()) {
      cleaned.parse().ok()
   } else {
      None
   }
}

/// One executed command, for the rate limit.
#[derive(Clone, Copy)]
struct Done {
   by:     u64,
   at_ms:  u64,
}

/// Rate limit: at most `max` commands per person inside the window.
#[derive(Default)]
pub struct Rate {
   done: Vec<Done>,
}

impl Rate {
   /// Records an attempt and says whether it may run. `False` comes with the
   /// seconds left to wait from `cooldown_secs`.
   pub fn try_run(&mut self, by: u64, now_ms: u64, window_secs: f64, max: u32) -> bool {
      let window_ms = seconds_ms(window_secs, 10.0, 300.0);
      self.done.retain(|done| now_ms.saturating_sub(done.at_ms) < window_ms);
      let recent = self.done.iter().filter(|done| done.by == by).count();
      #[expect(clippy::cast_possible_truncation, reason = "count of recent commands is small")]
      let blocked = (recent as u32) >= max.max(1);
      if !blocked {
         self.done.push(Done { by, at_ms: now_ms });
      }
      !blocked
   }

   /// Seconds until this person's oldest command in the window expires.
   #[must_use]
   pub fn cooldown_secs(&self, by: u64, now_ms: u64, window_secs: f64) -> u64 {
      let window_ms = seconds_ms(window_secs, 10.0, 300.0);
      self.done
         .iter()
         .filter(|done| done.by == by)
         .map(|done| done.at_ms)
         .min()
         .map_or(0, |oldest| {
            let left = window_ms.saturating_sub(now_ms.saturating_sub(oldest));
            left.div_ceil(1_000)
         })
   }
}

/// Seconds clamped to the given range, in milliseconds.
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
      Allowed,
      Rate,
      target,
   };

   #[test]
   fn allowed_round_trips() {
      let mut allowed = Allowed::decode("9\n3\njunk\n9\n");
      assert!(allowed.has(9));
      assert!(allowed.has(3));
      assert_eq!(allowed.encode(), "3\n9");
      assert!(!allowed.toggle(9));
      assert!(allowed.toggle(9));
   }

   #[test]
   fn target_parses_ids_and_mentions() {
      assert_eq!(target("!vb 123456789012345678", "!vb"), Some(123_456_789_012_345_678));
      assert_eq!(target("!vb <@12345678901234567>", "!vb"), Some(12_345_678_901_234_567));
      assert_eq!(target("!vb <@!12345678901234567> please", "!vb"), Some(12_345_678_901_234_567));
      assert_eq!(target("hello 123456789012345678", "!vb"), None);
      assert_eq!(target("!vb soon", "!vb"), None);
      assert_eq!(target("!vb 123", "!vb"), None);
   }

   #[test]
   fn rate_limit_blocks_then_opens() {
      let mut rate = Rate::default();
      assert!(rate.try_run(7, 0, 30.0, 2));
      assert!(rate.try_run(7, 1_000, 30.0, 2));
      assert!(!rate.try_run(7, 2_000, 30.0, 2));
      assert_eq!(rate.cooldown_secs(7, 2_000, 30.0), 28);
      assert!(rate.try_run(8, 2_000, 30.0, 2));
      assert!(rate.try_run(7, 31_000, 30.0, 2));
   }
}
