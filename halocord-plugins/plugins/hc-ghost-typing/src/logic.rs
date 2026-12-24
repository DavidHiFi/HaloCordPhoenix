//! Timing and wording for Ghost Typing.

/// Discord shows "is typing" for about 10 seconds after each ping.
pub const LONGEST_GAP_SECONDS: f64 = 9.0;
pub const SHORTEST_GAP_SECONDS: f64 = 3.0;

/// The gap between pings in milliseconds, kept where the indicator never blinks off.
pub fn gap_ms(seconds: f64) -> u32 {
   let seconds = if seconds.is_finite() { seconds } else { 8.0 };
   (seconds.clamp(SHORTEST_GAP_SECONDS, LONGEST_GAP_SECONDS) * 1000.0).round() as u32
}

/// When typing should stop by itself, in milliseconds since the epoch, or never.
pub fn deadline(started_ms: u64, minutes: f64) -> Option<u64> {
   if !minutes.is_finite() || minutes <= 0.0 {
      return None;
   }
   Some(started_ms.saturating_add((minutes.min(24.0 * 60.0) * 60_000.0) as u64))
}

/// The button's label for how many channels are on and whether this one is.
pub fn label(here: bool, count: usize) -> String {
   match (here, count) {
      (_, 0) => "Ghost typing (off)".to_owned(),
      (true, 1) => "Ghost typing here (on)".to_owned(),
      (true, n) => format!("Ghost typing here and in {} more", n - 1),
      (false, 1) => "Ghost typing in 1 other channel".to_owned(),
      (false, n) => format!("Ghost typing in {n} other channels"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn gap_stays_in_range() {
      assert_eq!(gap_ms(8.0), 8000);
      assert_eq!(gap_ms(1.0), 3000);
      assert_eq!(gap_ms(30.0), 9000);
      assert_eq!(gap_ms(f64::NAN), 8000);
   }

   #[test]
   fn deadline_off_and_on() {
      assert_eq!(deadline(1000, 0.0), None);
      assert_eq!(deadline(1000, -3.0), None);
      assert_eq!(deadline(1000, 2.0), Some(121_000));
      assert_eq!(deadline(0, 99_999.0), Some(86_400_000));
   }

   #[test]
   fn labels() {
      assert_eq!(label(false, 0), "Ghost typing (off)");
      assert_eq!(label(true, 1), "Ghost typing here (on)");
      assert_eq!(label(true, 3), "Ghost typing here and in 2 more");
      assert_eq!(label(false, 1), "Ghost typing in 1 other channel");
      assert_eq!(label(false, 2), "Ghost typing in 2 other channels");
   }
}
