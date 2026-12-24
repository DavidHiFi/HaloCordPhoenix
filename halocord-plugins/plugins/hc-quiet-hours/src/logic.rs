//! Quiet window timing, with no Sunbird calls, so it tests on the host.

const HOUR_MS: u64 = 3_600_000;
const DAY_S: i64 = 86_400;

/// An hour setting kept between 0 and 23.
#[must_use]
pub fn hour(setting: f64) -> u8 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=23")]
   let hour = setting.round().clamp(0.0, 23.0) as u8;
   hour
}

/// Whether `now` falls in the window, which may wrap past midnight (23 to 8).
#[must_use]
pub fn quiet(now: u8, start: u8, end: u8) -> bool {
   if start <= end { now >= start && now < end } else { now >= start || now < end }
}

/// The local hour at `at` milliseconds since the epoch, `offset` seconds east of UTC.
#[must_use]
pub fn local_hour(at: u64, offset: i32) -> u8 {
   let seconds = i64::try_from(at / 1000).unwrap_or(0) + i64::from(offset);
   #[expect(clippy::cast_possible_truncation, reason = "0..=23")]
   let hour = (seconds.rem_euclid(DAY_S) / 3600) as u8;
   hour
}

/// Milliseconds to the next full hour, at least one second.
#[must_use]
pub fn wait_ms(at: u64, offset: i32) -> u32 {
   let shift = u64::try_from(i64::from(offset).rem_euclid(3600)).unwrap_or(0) * 1000;
   let left = HOUR_MS - (at + shift) % HOUR_MS;
   u32::try_from(left.max(1000)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn window_wraps_past_midnight() {
      assert!(quiet(23, 23, 8));
      assert!(quiet(3, 23, 8));
      assert!(!quiet(8, 23, 8));
      assert!(!quiet(12, 23, 8));
   }

   #[test]
   fn window_inside_one_day() {
      assert!(quiet(13, 12, 14));
      assert!(!quiet(14, 12, 14));
      assert!(!quiet(5, 5, 5));
   }

   #[test]
   fn hour_setting_is_clamped() {
      assert_eq!(hour(-3.0), 0);
      assert_eq!(hour(30.0), 23);
      assert_eq!(hour(7.4), 7);
   }

   #[test]
   fn local_hour_counts_the_offset() {
      assert_eq!(local_hour(0, 0), 0);
      assert_eq!(local_hour(0, 10 * 3600), 10);
      assert_eq!(local_hour(0, -3600), 23);
   }

   #[test]
   fn wait_reaches_the_next_hour() {
      assert_eq!(wait_ms(0, 0), 3_600_000);
      assert_eq!(wait_ms(3_599_500, 0), 1000);
      assert_eq!(wait_ms(0, 1800), 1_800_000);
   }
}
