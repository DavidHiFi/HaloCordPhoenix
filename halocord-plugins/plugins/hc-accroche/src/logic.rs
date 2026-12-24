//! Pure parts of Hook, tested on the host.

/// A seat is a server and channel pair.
pub type Seat = (u64, u64);

/// Where to move a hooked person: your channel, when they are in voice, you
/// are in voice, and it is not the same channel.
#[must_use]
pub fn hook_move(mine: Option<Seat>, theirs: Option<Seat>) -> Option<Seat> {
   match (mine, theirs) {
      (Some((_, my_channel)), Some((guild, their_channel))) if my_channel != their_channel => {
         Some((guild, my_channel))
      },
      _ => None,
   }
}

/// Where to return to: the anchored person's seat, when you are in voice, they
/// are in voice, and you are not already there.
#[must_use]
pub fn anchor_return(mine: Option<Seat>, theirs: Option<Seat>) -> Option<Seat> {
   match (mine, theirs) {
      (Some(my_seat), Some(their_seat)) if my_seat != their_seat => Some(their_seat),
      _ => None,
   }
}

/// The reconnect wait in milliseconds, kept inside the original 500 to 5000.
#[must_use]
pub fn reconnect_ms(seconds: f64) -> u32 {
   if seconds.is_finite() {
      ((seconds * 1000.0) as i64).clamp(500, 5000) as u32
   } else {
      1000
   }
}

/// The anchor wait in milliseconds, kept inside the original 1000 to 10000.
#[must_use]
pub fn anchor_ms(seconds: f64) -> u32 {
   if seconds.is_finite() {
      ((seconds * 1000.0) as i64).clamp(1000, 10_000) as u32
   } else {
      2000
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn hook_moves() {
      assert_eq!(hook_move(Some((1, 10)), Some((1, 11))), Some((1, 10)));
      assert_eq!(hook_move(Some((1, 10)), Some((1, 10))), None);
      assert_eq!(hook_move(None, Some((1, 11))), None);
      assert_eq!(hook_move(Some((1, 10)), None), None);
   }

   #[test]
   fn anchor_returns() {
      assert_eq!(anchor_return(Some((1, 11)), Some((1, 10))), Some((1, 10)));
      assert_eq!(anchor_return(Some((1, 10)), Some((1, 10))), None);
      assert_eq!(anchor_return(None, Some((1, 10))), None);
      assert_eq!(anchor_return(Some((1, 11)), None), None);
   }

   #[test]
   fn waits_clamp() {
      assert_eq!(reconnect_ms(1.0), 1000);
      assert_eq!(reconnect_ms(0.1), 500);
      assert_eq!(reconnect_ms(30.0), 5000);
      assert_eq!(reconnect_ms(f64::NAN), 1000);
      assert_eq!(anchor_ms(2.0), 2000);
      assert_eq!(anchor_ms(0.1), 1000);
      assert_eq!(anchor_ms(30.0), 10_000);
      assert_eq!(anchor_ms(f64::INFINITY), 2000);
   }
}
