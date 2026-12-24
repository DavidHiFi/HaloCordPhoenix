//! Whether the super-reactions switch should be held: while the setting is
//! on, once, and not again after Sunbird refuses it in this run.

/// What to do about holding Sunbird's `super-reactions` switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
   /// Leave things as they are.
   Stay,
   /// Take the switch.
   On,
   /// Let the switch go.
   Off,
}

/// The turn for a setting of `want`, a hold already taken (`holding`), and a
/// refusal already seen this run (`refused`).
#[must_use]
pub fn turn(want: bool, holding: bool, refused: bool) -> Turn {
   match (want, holding, refused) {
      (true, false, false) => Turn::On,
      (false, true, _) => Turn::Off,
      _ => Turn::Stay,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn turns_follow_the_setting() {
      assert_eq!(turn(true, false, false), Turn::On);
      assert_eq!(turn(true, true, false), Turn::Stay);
      assert_eq!(turn(true, false, true), Turn::Stay);
      assert_eq!(turn(false, true, false), Turn::Off);
      assert_eq!(turn(false, false, false), Turn::Stay);
   }
}
