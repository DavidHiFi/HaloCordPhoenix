/// Whether a mention is aimed at `me`: a direct mention from somebody else,
/// or, when those are off, an @everyone or @here in the text.
#[must_use]
pub fn aimed(mentions: &[u64], author: Option<u64>, me: Option<u64>, everyone: bool) -> bool {
   let Some(me) = me else {
      return false;
   };
   if author == Some(me) {
      return false;
   }
   mentions.contains(&me) || everyone
}

/// How long to leave between jumps, in milliseconds. The value is seconds,
/// clamped so a stray setting cannot pin the client in a jump loop.
#[must_use]
pub fn cooldown_ms(seconds: f64) -> u64 {
   if seconds.is_finite() && seconds > 0.0 {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let ms = (seconds.min(60.0) * 1000.0) as u64;
      ms
   } else {
      0
   }
}

#[cfg(test)]
mod tests {
   use super::{aimed, cooldown_ms};

   #[test]
   fn direct_mention_counts() {
      assert!(aimed(&[7, 9], Some(7), Some(9), false));
   }

   #[test]
   fn no_mention_no_jump() {
      assert!(!aimed(&[7], Some(7), Some(9), false));
   }

   #[test]
   fn own_message_never_jumps() {
      assert!(!aimed(&[9], Some(9), Some(9), true));
   }

   #[test]
   fn everyone_counts_when_allowed() {
      assert!(aimed(&[], Some(7), Some(9), true));
   }

   #[test]
   fn signed_out_never_jumps() {
      assert!(!aimed(&[9], Some(7), None, true));
   }

   #[test]
   fn cooldown_clamps() {
      assert_eq!(cooldown_ms(2.0), 2_000);
      assert_eq!(cooldown_ms(0.0), 0);
      assert_eq!(cooldown_ms(-3.0), 0);
      assert_eq!(cooldown_ms(f64::NAN), 0);
      assert_eq!(cooldown_ms(500.0), 60_000);
   }
}
