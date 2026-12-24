//! Typing sounds from message box changes. Kept free of the SDK so it tests on the host.
//!
//! Plugins hear the message box change, not raw key presses, so a change is sorted
//! into typing, deleting and sending (the box emptying after Enter) by comparing
//! the old text with the new. Arrow keys and other keys that leave the text alone
//! stay silent.

/// What one message box change was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   /// Text was added.
   Typed,
   /// Text was taken away.
   Deleted,
   /// The box emptied, which is what sending does.
   Sent,
}

/// The kind of change from `before` to `after`, or none when nothing changed.
#[must_use]
pub fn kind(before: &str, after: &str) -> Option<Kind> {
   if before == after {
      return None;
   }
   if after.is_empty() {
      return Some(Kind::Sent);
   }
   let before_len = before.chars().count();
   let after_len = after.chars().count();
   if after_len > before_len {
      Some(Kind::Typed)
   } else {
      Some(Kind::Deleted)
   }
}

/// The volume, kept between 0 and 100.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "rounded and clamped first"
)]
pub const fn volume(value: f64) -> u8 {
   let value = if value.is_nan() { 100.0 } else { value.round() };
   let value = if value < 0.0 {
      0.0
   } else if value > 100.0 {
      100.0
   } else {
      value
   };
   value as u8
}

/// Whether `bytes` starts like a WAV or an MP3 file, which are the kinds the packs hold.
#[must_use]
pub fn is_sound(bytes: &[u8]) -> bool {
   match bytes {
      [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..]
      | [b'I', b'D', b'3', ..] => true,
      [0xff, second, ..] => second & 0xe0 == 0xe0,
      _ => false,
   }
}

/// A small seeded number maker, so the click varies from key to key.
pub struct Dice(u64);

impl Dice {
   pub const fn new(seed: u64) -> Self {
      Self(seed ^ 0x9E37_79B9_7F4A_7C15)
   }

   pub const fn next(&mut self) -> u64 {
      self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
      let mut z = self.0;
      z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
      z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
      z ^ (z >> 31)
   }

   /// An index into `count` sounds, or none when there are none.
   pub fn pick(&mut self, count: usize) -> Option<usize> {
      if count == 0 {
         return None;
      }
      let at = usize::try_from(self.next() % count as u64).unwrap_or(0);
      Some(at)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sorts_changes() {
      assert_eq!(kind("", ""), None);
      assert_eq!(kind("", "a"), Some(Kind::Typed));
      assert_eq!(kind("abc", "abcd"), Some(Kind::Typed));
      assert_eq!(kind("abcd", "abc"), Some(Kind::Deleted));
      assert_eq!(kind("abc", ""), Some(Kind::Sent));
      assert_eq!(kind("same", "same"), None);
   }

   #[test]
   fn volume_clamps() {
      assert_eq!(volume(100.0), 100);
      assert_eq!(volume(49.6), 50);
      assert_eq!(volume(-1.0), 0);
      assert_eq!(volume(400.0), 100);
      assert_eq!(volume(f64::NAN), 100);
   }

   #[test]
   fn spots_sound_files() {
      assert!(is_sound(b"RIFFxxxxWAVEfmt "));
      assert!(is_sound(b"ID3xxxxxxx"));
      assert!(is_sound(&[0xff, 0xfb, 0x90]));
      assert!(!is_sound(b"RIFF"));
      assert!(!is_sound(b"<html>"));
   }

   #[test]
   fn dice_picks_in_range() {
      let mut dice = Dice::new(7);
      assert_eq!(dice.pick(0), None);
      for _ in 0..20 {
         assert!(dice.pick(3).is_some_and(|at| at < 3));
      }
   }
}
