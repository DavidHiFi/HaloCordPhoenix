//! The delay rules, kept apart from the host calls so they can be tested.

/// The original's default delay, in seconds.
pub const DEFAULT_SECONDS: f64 = 5.0;

/// The delay in ms: the original took 1 to 3600 seconds and fell back to 5 for a bad value.
pub fn delay_ms(seconds: f64) -> u64 {
   let seconds = if seconds.is_finite() { seconds } else { DEFAULT_SECONDS };
   (seconds.clamp(1.0, 3600.0) * 1000.0).round() as u64
}

/// The header button's words, the original's tooltip.
pub fn label(active: bool) -> &'static str {
   if active {
      "timeDelete: ON"
   } else {
      "timeDelete: OFF"
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn delay_is_clamped_like_the_original() {
      assert_eq!(delay_ms(5.0), 5_000);
      assert_eq!(delay_ms(0.0), 1_000);
      assert_eq!(delay_ms(-3.0), 1_000);
      assert_eq!(delay_ms(9_999.0), 3_600_000);
      assert_eq!(delay_ms(f64::NAN), 5_000);
      assert_eq!(delay_ms(1.5), 1_500);
   }

   #[test]
   fn label_matches_the_original() {
      assert_eq!(label(true), "timeDelete: ON");
      assert_eq!(label(false), "timeDelete: OFF");
   }
}
