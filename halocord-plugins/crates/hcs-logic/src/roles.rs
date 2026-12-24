//! Which colour a person's roles give their name, and how a colour is packed for drawing.

/// One role: its id, colour (0xRRGGBB, 0 for none) and place in the list.
pub type Role = (u64, u32, u64);

/// The colour of `held`'s highest role that has one. Discord orders roles by position, then by
/// id with the older role on top. None when no held role carries a colour.
#[must_use]
pub fn top_colour(held: &[u64], roles: &[Role]) -> Option<u32> {
   roles
      .iter()
      .filter(|(id, colour, _)| *colour != 0 && held.contains(id))
      .max_by(|(id_a, _, pos_a), (id_b, _, pos_b)| pos_a.cmp(pos_b).then(id_b.cmp(id_a)))
      .map(|(_, colour, _)| *colour)
}

/// Strength percent (0 to 100) as an alpha byte.
#[must_use]
pub fn alpha(percent: f64) -> u32 {
   if !percent.is_finite() || percent <= 0.0 {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
   let byte = (percent.min(100.0) * 255.0 / 100.0).round() as u32;
   byte
}

/// `rgb` (0xRRGGBB) with `alpha` packed in front, as decorations take.
#[must_use]
pub const fn argb(rgb: u32, alpha: u32) -> u32 {
   ((alpha & 0xFF) << 24) | (rgb & 0x00FF_FFFF)
}

/// Splits one of the cache's `<server>:<channel>` keys. The server is 0 for a private chat.
#[must_use]
pub fn split_key(key: &str) -> Option<(u64, u64)> {
   let (guild, channel) = key.split_once(':')?;
   Some((guild.parse().ok()?, channel.parse().ok()?))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn picks_highest_coloured_role() {
      let roles = [(10, 0x111111, 1), (20, 0x222222, 5), (30, 0, 9), (40, 0x444444, 5)];
      // Role 30 sits highest but has no colour; 20 is older than 40, so it sits above it.
      assert_eq!(top_colour(&[10, 20, 30, 40], &roles), Some(0x222222));
      assert_eq!(top_colour(&[10], &roles), Some(0x111111));
      assert_eq!(top_colour(&[30], &roles), None);
      assert_eq!(top_colour(&[], &roles), None);
   }

   #[test]
   fn strength_becomes_alpha() {
      assert_eq!(alpha(0.0), 0);
      assert_eq!(alpha(-5.0), 0);
      assert_eq!(alpha(30.0), 77);
      assert_eq!(alpha(250.0), 255);
      assert_eq!(alpha(f64::NAN), 0);
   }

   #[test]
   fn packs_and_splits() {
      assert_eq!(argb(0x222222, 77), 0x4D22_2222);
      assert_eq!(split_key("00000000000000000042:00000000000000000007"), Some((42, 7)));
      assert_eq!(split_key("00000000000000000000:00000000000000000007"), Some((0, 7)));
      assert_eq!(split_key("7"), None);
   }
}
