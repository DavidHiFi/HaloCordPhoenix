//! Plain pieces of Role Colour Everywhere: picking a member's top coloured
//! role and turning a strength setting into a colour alpha.

/// The colour (0xRRGGBB) of `held`'s highest role that has one, from the
/// guild's `(id, colour, position)` rows. Discord orders roles by position,
/// then by id, both highest first. None when no held role carries a colour.
#[must_use]
pub fn top_colour(held: &[u64], roles: &[(u64, u32, u64)]) -> Option<u32> {
   roles
      .iter()
      .filter(|(id, colour, _)| *colour != 0 && held.contains(id))
      .max_by(|(id_a, _, pos_a), (id_b, _, pos_b)| pos_a.cmp(pos_b).then(id_a.cmp(id_b)))
      .map(|(_, colour, _)| *colour)
}

/// Strength percent (0 to 100) as an alpha byte.
#[must_use]
pub fn alpha(percent: f64) -> u32 {
   if !percent.is_finite() || percent <= 0.0 {
      return 0;
   }
   let value = (percent.min(100.0) * 255.0 / 100.0).round();
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
   let byte = value as u32;
   byte.min(255)
}

/// `rgb` (0xRRGGBB) with `alpha` packed in front, as decorations take.
#[must_use]
pub fn argb(rgb: u32, alpha: u32) -> u32 {
   ((alpha & 0xFF) << 24) | (rgb & 0x00FF_FFFF)
}

/// Zero-pads an id to 20 digits, the cache's key form.
#[must_use]
pub fn padded(id: u64) -> String {
   format!("{id:020}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn picks_highest_coloured_role() {
      let roles = [(10, 0x111111, 1), (20, 0x222222, 5), (30, 0, 9), (40, 0x444444, 5)];
      // Role 30 sits highest but has no colour; 40 beats 20 on the id tie-break.
      assert_eq!(top_colour(&[10, 20, 30, 40], &roles), Some(0x444444));
      assert_eq!(top_colour(&[10], &roles), Some(0x111111));
      assert_eq!(top_colour(&[30], &roles), None);
      assert_eq!(top_colour(&[], &roles), None);
   }

   #[test]
   fn strength_becomes_alpha() {
      assert_eq!(alpha(0.0), 0);
      assert_eq!(alpha(-5.0), 0);
      assert_eq!(alpha(100.0), 255);
      assert_eq!(alpha(30.0), 77);
      assert_eq!(alpha(250.0), 255);
      assert_eq!(alpha(f64::NAN), 0);
   }

   #[test]
   fn packs_argb() {
      assert_eq!(argb(0x222222, 77), 0x4D22_2222);
      assert_eq!(padded(42), "00000000000000000042");
   }
}
