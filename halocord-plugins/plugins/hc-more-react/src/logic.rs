//! The quick-reaction count. Kept free of the SDK so it tests on the host.

/// The most quick reactions the switch accepts.
pub const MOST: u8 = 20;

/// The count, rounded and kept between 1 and [`MOST`].
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "rounded and clamped first"
)]
pub const fn reactions(value: f64) -> u8 {
   let count = if value.is_nan() {
      1.0
   } else {
      value.round()
   };
   let count = if count < 1.0 {
      1.0
   } else if count > MOST as f64 {
      MOST as f64
   } else {
      count
   };
   count as u8
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keeps_the_setting() {
      assert_eq!(reactions(5.0), 5);
      assert_eq!(reactions(3.0), 3);
      assert_eq!(reactions(20.0), 20);
   }

   #[test]
   fn rounds_and_clamps() {
      assert_eq!(reactions(2.6), 3);
      assert_eq!(reactions(0.0), 1);
      assert_eq!(reactions(-4.0), 1);
      assert_eq!(reactions(99.0), MOST);
      assert_eq!(reactions(f64::NAN), 1);
   }
}
