//! The volume maths for Universal Volume: one setting, kept inside the
//! 0 to 200 Discord lets a voice slider hold.

/// The setting as a volume percent, rounded and clamped to 0 to 200.
#[must_use]
pub fn volume(setting: f64) -> u32 {
   if setting.is_finite() {
      setting.round().clamp(0.0, 200.0) as u32
   } else {
      100
   }
}

/// Whether `user` still needs levelling in a channel where `leveled` already
/// holds who was set: not yourself, and not twice.
#[must_use]
pub fn needs(user: u64, me: Option<u64>, leveled: bool) -> bool {
   Some(user) != me && !leveled
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn volumes_clamp() {
      assert_eq!(volume(100.0), 100);
      assert_eq!(volume(0.0), 0);
      assert_eq!(volume(200.0), 200);
      assert_eq!(volume(250.0), 200);
      assert_eq!(volume(-5.0), 0);
      assert_eq!(volume(99.6), 100);
      assert_eq!(volume(f64::NAN), 100);
   }

   #[test]
   fn levelling_skips_self_and_done() {
      assert!(needs(2, Some(1), false));
      assert!(!needs(1, Some(1), false));
      assert!(!needs(2, Some(1), true));
      assert!(needs(2, None, false));
   }
}
