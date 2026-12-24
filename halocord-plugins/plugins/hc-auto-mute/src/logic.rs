//! When an idle or crowded-out mic gets muted, as TestCord's AutoMute
//! does: after the timeout with no speaking, or when a non-friend joins
//! the channel. The decisions here are pure; the plugin polls Discord's
//! voice state every couple of seconds and asks them.

/// How often the plugin looks at your voice state.
pub const POLL_MS: u32 = 2000;
/// The shortest inactivity timeout, seconds.
pub const LEAST_TIMEOUT: f64 = 15.0;
/// The longest inactivity timeout, seconds.
pub const MOST_TIMEOUT: f64 = 900.0;

/// The timeout setting in milliseconds, clamped to the original's range.
#[must_use]
pub fn timeout_ms(seconds: f64) -> u64 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped positive")]
   let ms = (seconds.clamp(LEAST_TIMEOUT, MOST_TIMEOUT) * 1000.0) as u64;
   ms
}

/// Whether the inactivity mute is due: in voice, not already muted, and
/// silent since `last_spoken` for at least the timeout.
#[must_use]
pub fn due(last_spoken: u64, now: u64, timeout: u64, in_voice: bool, muted: bool) -> bool {
   in_voice && !muted && now >= last_spoken.saturating_add(timeout)
}

/// Who is in `after` but was not in `before`, in `after` order.
#[must_use]
pub fn newcomers(before: &[u64], after: &[u64]) -> Vec<u64> {
   after.iter().copied().filter(|id| !before.contains(id)).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn due_times() {
      assert!(due(1_000, 301_000, 300_000, true, false));
      assert!(!due(1_000, 300_999, 300_000, true, false));
      assert!(!due(1_000, 301_000, 300_000, false, false));
      assert!(!due(1_000, 301_000, 300_000, true, true));
      assert!(due(u64::MAX - 10, u64::MAX, 300_000, true, false));
   }

   #[test]
   fn joining() {
      assert_eq!(newcomers(&[1, 2], &[2, 3, 1, 4]), [3, 4]);
      assert_eq!(newcomers(&[1], &[1]), Vec::<u64>::new());
      assert_eq!(newcomers(&[], &[7]), [7]);
   }

   #[test]
   fn timeouts() {
      assert_eq!(timeout_ms(300.0), 300_000);
      assert_eq!(timeout_ms(1.0), 15_000);
      assert_eq!(timeout_ms(9999.0), 900_000);
   }
}
