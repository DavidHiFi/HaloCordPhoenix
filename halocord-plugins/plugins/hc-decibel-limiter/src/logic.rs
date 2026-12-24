//! How loud is too loud, and when the same person may trigger it again. Kept
//! free of the SDK so it tests on the host.
//!
//! The web original read Discord's inbound RTP audio level (0 to 1) and muted
//! at a percentage of full scale. Phoenix reports loudness in dBFS instead
//! (0 is full scale, -100 is silence), so a percentage here is the same share
//! of full scale after converting back: 85% is about -1.4 dBFS.

/// A threshold percentage clamped to the original slider's 30 to 99.
#[must_use]
pub fn threshold(raw: f64) -> u32 {
   let value = if raw.is_finite() { raw.round() } else { 85.0 };
   u32::try_from(value as i64).unwrap_or(85).clamp(30, 99)
}

/// A duration in milliseconds clamped between `min` and `max`.
#[must_use]
pub fn duration(raw: f64, min: u64, max: u64, fallback: u64) -> u64 {
   if raw.is_finite() {
      let value = raw.round();
      if value >= 0.0 {
         return (value as u64).clamp(min, max);
      }
   }
   fallback
}

/// How loud `db` (dBFS) is, as a percentage of full scale, 0 to 100.
#[must_use]
pub fn percent(db: f32) -> u32 {
   if !db.is_finite() || db <= -100.0 {
      return 0;
   }
   let share = 10f32.powf(db / 20.0) * 100.0;
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "share is clamped to 0..=100 first")]
   let rounded = share.clamp(0.0, 100.0).round() as u32;
   rounded
}

/// The loudness percentage when `db` reaches `at` percent, or none below it.
#[must_use]
pub fn loud(db: f32, at: u32) -> Option<u32> {
   let level = percent(db);
   (level >= at && level > 0).then_some(level)
}

/// Whether a person last triggered at `last` may trigger again at `now`.
#[must_use]
pub const fn cooldown_ok(last: u64, now: u64, cooldown: u64) -> bool {
   last == 0 || now.saturating_sub(last) >= cooldown
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn converts_dbfs_to_percent() {
      assert_eq!(percent(0.0), 100);
      assert_eq!(percent(-100.0), 0);
      assert_eq!(percent(-6.0), 50);
      assert_eq!(percent(-20.0), 10);
      assert_eq!(percent(f32::NAN), 0);
   }

   #[test]
   fn triggers_at_the_threshold() {
      assert_eq!(loud(0.0, 85), Some(100));
      assert_eq!(loud(-1.0, 85), Some(89));
      assert_eq!(loud(-2.0, 85), None);
      assert_eq!(loud(-100.0, 30), None);
   }

   #[test]
   fn clamps_settings_like_the_original_sliders() {
      assert_eq!(threshold(85.4), 85);
      assert_eq!(threshold(10.0), 30);
      assert_eq!(threshold(140.0), 99);
      assert_eq!(threshold(f64::NAN), 85);
      assert_eq!(duration(1200.0, 300, 5000, 1200), 1200);
      assert_eq!(duration(50.0, 300, 5000, 1200), 300);
      assert_eq!(duration(-1.0, 300, 5000, 1200), 1200);
   }

   #[test]
   fn waits_out_the_cooldown() {
      assert!(cooldown_ok(0, 1000, 2000));
      assert!(!cooldown_ok(1000, 2999, 2000));
      assert!(cooldown_ok(1000, 3000, 2000));
   }
}
