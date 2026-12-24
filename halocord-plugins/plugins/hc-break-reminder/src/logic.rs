//! Break timing, with no Sunbird calls, so it tests on the host.

const MINUTE_MS: u64 = 60_000;

/// The stretch in milliseconds, with the minutes setting kept between 1 and 720.
#[must_use]
pub fn stretch(minutes: f64) -> u64 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=720")]
   let minutes = minutes.clamp(1.0, 720.0).round() as u64;
   minutes * MINUTE_MS
}

/// Whether a reminder is due at `now`, given when the clock started and how many have shown.
#[must_use]
pub fn due(started: u64, shown: u64, stretch: u64, now: u64) -> bool {
   now.saturating_sub(started) >= stretch.saturating_mul(shown + 1)
}

/// How long you've been on, like `1 hour 30 minutes`.
#[must_use]
pub fn spent(started: u64, now: u64) -> String {
   let minutes = now.saturating_sub(started) / MINUTE_MS;
   let (hours, minutes) = (minutes / 60, minutes % 60);
   let unit = |count: u64, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
   match (hours, minutes) {
      (0, minutes) => unit(minutes, "minute"),
      (hours, 0) => unit(hours, "hour"),
      (hours, minutes) => format!("{} {}", unit(hours, "hour"), unit(minutes, "minute")),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn stretch_is_clamped() {
      assert_eq!(stretch(0.0), MINUTE_MS);
      assert_eq!(stretch(60.0), 60 * MINUTE_MS);
      assert_eq!(stretch(10_000.0), 720 * MINUTE_MS);
   }

   #[test]
   fn due_after_each_stretch() {
      let stretch = 10;
      assert!(!due(100, 0, stretch, 109));
      assert!(due(100, 0, stretch, 110));
      assert!(!due(100, 1, stretch, 119));
      assert!(due(100, 1, stretch, 120));
   }

   #[test]
   fn spent_reads_plainly() {
      assert_eq!(spent(0, MINUTE_MS), "1 minute");
      assert_eq!(spent(0, 60 * MINUTE_MS), "1 hour");
      assert_eq!(spent(0, 150 * MINUTE_MS), "2 hours 30 minutes");
   }
}
