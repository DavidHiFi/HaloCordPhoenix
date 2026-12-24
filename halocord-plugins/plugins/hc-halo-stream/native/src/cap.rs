//! The Go Live bit rate cap: how the hook changes the most a video send stream may take.

/// The least and most cap accepted, bit/s.
pub const LEAST_CAP: u64 = 2_500_000;
pub const MOST_CAP: u64 = 100_000_000;

/// `kbps` from the plugin as bit/s, held between [`LEAST_CAP`] and [`MOST_CAP`]; 0 is off.
#[must_use]
pub const fn cap_from_kbps(kbps: u64) -> u64 {
   if kbps == 0 {
      return 0;
   }
   let bits = kbps.saturating_mul(1000);
   if bits < LEAST_CAP {
      LEAST_CAP
   } else if bits > MOST_CAP {
      MOST_CAP
   } else {
      bits
   }
}

/// The most to write in place of Discord's `most`, or None to leave it. Only a stream Discord
/// already gives more than its lower default (`sd_default`, 3.5 Mbit/s: a camera at 720p30 or
/// less, or a small layer) is raised, never lowered, and only while a cap is set.
#[must_use]
pub const fn raised(most: u64, cap: u64, sd_default: u64) -> Option<u64> {
   if cap == 0 || most <= sd_default || most >= cap {
      None
   } else {
      Some(cap)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_cap_is_held_in_range() {
      assert_eq!(cap_from_kbps(0), 0);
      assert_eq!(cap_from_kbps(50_000), 50_000_000);
      assert_eq!(cap_from_kbps(1), LEAST_CAP);
      assert_eq!(cap_from_kbps(10_000_000), MOST_CAP);
      assert_eq!(cap_from_kbps(u64::MAX), MOST_CAP);
   }

   #[test]
   fn only_hd_streams_are_raised() {
      let sd = 3_500_000;
      assert_eq!(raised(9_000_000, 50_000_000, sd), Some(50_000_000));
      assert_eq!(raised(10_000_000, 50_000_000, sd), Some(50_000_000));
      assert_eq!(raised(3_500_000, 50_000_000, sd), None);
      assert_eq!(raised(600_000, 50_000_000, sd), None);
      assert_eq!(raised(9_000_000, 0, sd), None);
      assert_eq!(raised(60_000_000, 50_000_000, sd), None);
      assert_eq!(raised(50_000_000, 50_000_000, sd), None);
   }
}
