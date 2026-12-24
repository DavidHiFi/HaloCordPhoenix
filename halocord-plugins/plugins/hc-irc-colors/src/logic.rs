//! The colour Vencord's IrcColors gives a person: the xxHash64 of their id picks the hue.

const P1: u64 = 11_400_714_785_074_694_791;
const P2: u64 = 14_029_467_366_897_019_727;
const P3: u64 = 1_609_587_929_392_839_161;
const P4: u64 = 9_650_029_242_287_828_579;
const P5: u64 = 2_870_177_450_012_600_261;

/// Hues closer than this look alike in a private chat.
const TOO_CLOSE: u32 = 70;

const fn round(acc: u64, lane: u64) -> u64 {
   acc.wrapping_add(lane.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1)
}

const fn merge(acc: u64, lane: u64) -> u64 {
   (acc ^ round(0, lane)).wrapping_mul(P1).wrapping_add(P4)
}

fn little_endian(bytes: &[u8]) -> u64 {
   bytes.iter().rev().fold(0, |value, byte| (value << 8) | u64::from(*byte))
}

/// xxHash64 of the text with seed 0.
#[must_use]
pub fn xxh64(text: &str) -> u64 {
   let bytes = text.as_bytes();
   let (stripes, rest) = bytes.as_chunks::<32>();
   let mut hash = if bytes.len() >= 32 {
      let mut lanes = [P1.wrapping_add(P2), P2, 0, 0_u64.wrapping_sub(P1)];
      for stripe in stripes {
         for (lane, part) in lanes.iter_mut().zip(stripe.as_chunks::<8>().0) {
            *lane = round(*lane, little_endian(part));
         }
      }
      let mixed = lanes
         .iter()
         .zip([1, 7, 12, 18])
         .fold(0_u64, |sum, (lane, turn)| sum.wrapping_add(lane.rotate_left(turn)));
      lanes.into_iter().fold(mixed, merge)
   } else {
      P5
   };
   hash = hash.wrapping_add(bytes.len() as u64);
   let (words, rest) = rest.as_chunks::<8>();
   for word in words {
      hash = (hash ^ round(0, little_endian(word))).rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
   }
   let (halves, rest) = rest.as_chunks::<4>();
   for half in halves {
      hash = (hash ^ little_endian(half).wrapping_mul(P1)).rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
   }
   for byte in rest {
      hash = (hash ^ u64::from(*byte).wrapping_mul(P5)).rotate_left(11).wrapping_mul(P1);
   }
   hash = (hash ^ (hash >> 33)).wrapping_mul(P2);
   hash = (hash ^ (hash >> 29)).wrapping_mul(P3);
   hash ^ (hash >> 32)
}

/// A person's hue in degrees. `seed` shuffles everyone.
#[must_use]
pub fn hue(user: u64, seed: &str) -> u32 {
   (xxh64(&format!("{user}{seed}")) % 360) as u32
}

/// `theirs`, turned to the far side of the colour wheel when it sits too close to `mine`.
#[must_use]
pub const fn apart(theirs: u32, mine: u32) -> u32 {
   let gap = theirs.abs_diff(mine);
   let gap = if gap > 180 { 360 - gap } else { gap };
   if gap < TOO_CLOSE { (theirs + 180) % 360 } else { theirs }
}

/// CSS `hsl()` as solid 0xAARRGGBB. Saturation and lightness are percentages.
#[must_use]
pub fn hsl(hue: u32, saturation: f64, lightness: f64) -> u32 {
   let part = |percent: f64| if percent.is_finite() { percent.clamp(0.0, 100.0) / 100.0 } else { 0.0 };
   let (saturation, lightness) = (part(saturation), part(lightness));
   let reach = saturation * lightness.min(1.0 - lightness);
   let channel = |offset: f64| {
      let place = (offset + f64::from(hue) / 30.0) % 12.0;
      let level = reach.mul_add(-(place - 3.0).min(9.0 - place).clamp(-1.0, 1.0), lightness);
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a level is 0 to 1")]
      let byte = (level * 255.0).round() as u32;
      byte
   };
   0xFF00_0000 | (channel(0.0) << 16) | (channel(8.0) << 8) | channel(4.0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn hashes_like_the_published_vectors() {
      assert_eq!(xxh64(""), 0xEF46_DB37_51D8_E999);
      assert_eq!(xxh64("a"), 0xD24E_C4F1_A98C_6E5B);
      assert_eq!(xxh64("abc"), 0x44BC_2CF5_AD77_0999);
   }

   #[test]
   fn seed_moves_people() {
      let user = 343_383_572_805_058_560;
      assert!(hue(user, "") < 360);
      assert_eq!(hue(user, ""), (xxh64("343383572805058560") % 360) as u32);
      assert_eq!(hue(user, "x"), (xxh64("343383572805058560x") % 360) as u32);
   }

   #[test]
   fn close_hues_move_apart() {
      assert_eq!(apart(10, 350), 190);
      assert_eq!(apart(300, 290), 120);
      assert_eq!(apart(100, 10), 100);
   }

   #[test]
   fn hsl_matches_css() {
      assert_eq!(hsl(0, 100.0, 50.0), 0xFFFF_0000);
      assert_eq!(hsl(120, 100.0, 50.0), 0xFF00_FF00);
      assert_eq!(hsl(240, 100.0, 70.0), 0xFF66_66FF);
      assert_eq!(hsl(77, 0.0, 100.0), 0xFFFF_FFFF);
      assert_eq!(hsl(77, f64::NAN, 0.0), 0xFF00_0000);
   }
}
