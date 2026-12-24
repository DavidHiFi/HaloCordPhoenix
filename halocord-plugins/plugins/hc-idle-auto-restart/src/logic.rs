//! When an idle restart is due, with no Sunbird calls, so it tests on the host.

/// The idle minutes setting, kept between 5 and 120.
#[must_use]
pub fn minutes(value: f64) -> u64 {
   let value = if value.is_finite() { value.clamp(5.0, 120.0) } else { 30.0 };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 5..=120")]
   let value = value.round() as u64;
   value
}

/// Whether to restart now. `idle` is seconds since the mouse or keyboard was used, `started` when
/// this run began and `last` when the plugin last restarted Discord, both in milliseconds. The
/// wait counts from the later of the last use and the start, and one absence restarts once.
#[must_use]
pub fn due(now: u64, idle: u64, started: u64, last: u64, minutes: u64) -> bool {
   let used = now.saturating_sub(idle.saturating_mul(1000));
   let wait = minutes * 60_000;
   now.saturating_sub(used.max(started)) >= wait && last < used
}

#[cfg(test)]
mod tests {
   use super::*;

   const MINUTE: u64 = 60_000;

   #[test]
   fn minutes_stay_in_range() {
      assert_eq!(minutes(1.0), 5);
      assert_eq!(minutes(30.0), 30);
      assert_eq!(minutes(500.0), 120);
      assert_eq!(minutes(f64::NAN), 30);
   }

   #[test]
   fn waits_for_the_whole_stretch() {
      let now = 1000 * MINUTE;
      assert!(due(now, 30 * 60, 0, 0, 30));
      assert!(!due(now, 29 * 60, 0, 0, 30));
      assert!(!due(now, 60 * 60, now - 10 * MINUTE, 0, 30));
   }

   #[test]
   fn one_absence_restarts_once() {
      let now = 1000 * MINUTE;
      let last = now - 40 * MINUTE;
      assert!(!due(now, 80 * 60, last, last, 30));
      assert!(due(now, 35 * 60, last, last, 30));
   }
}
