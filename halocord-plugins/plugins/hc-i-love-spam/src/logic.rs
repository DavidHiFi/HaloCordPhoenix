//! Pure parts of I Love Spam, tested on the host.

/// Discord's public user flag for an account it thinks sends spam.
pub const SPAMMER: u64 = 1 << 20;

/// The flags with the spammer bit cleared, or none when it was not set.
pub fn cleared(flags: u64) -> Option<u64> {
   (flags & SPAMMER != 0).then_some(flags & !SPAMMER)
}

/// The author keys that carry user flags on a message.
pub const FLAG_KEYS: [&str; 2] = ["public_flags", "flags"];

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn clears_only_the_spammer_bit() {
      assert_eq!(cleared(SPAMMER), Some(0));
      assert_eq!(cleared(SPAMMER | 64 | 1), Some(65));
   }

   #[test]
   fn leaves_clean_flags_alone() {
      assert_eq!(cleared(0), None);
      assert_eq!(cleared(64 | (1 << 22)), None);
   }
}
