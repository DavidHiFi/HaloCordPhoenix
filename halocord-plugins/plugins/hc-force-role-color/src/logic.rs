//! Reading the colour setting.

/// `#RGB`, `#RRGGBB` and the same without `#` as `0xRRGGBB`.
#[must_use]
pub fn colour(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let full: String = match hex.len() {
      3 => hex.chars().flat_map(|digit| [digit, digit]).collect(),
      6 => hex.to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&full, 16).ok()
}

/// `0xRRGGBB` as the opaque `0xAARRGGBB` decorations take.
#[must_use]
pub const fn argb(rgb: u32) -> u32 {
   0xFF00_0000 | (rgb & 0x00FF_FFFF)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn colours() {
      assert_eq!(colour("#f00"), Some(0xFF_00_00));
      assert_eq!(colour(" 89B4FA "), Some(0x89_B4_FA));
      assert_eq!(colour("#89B4FA00"), None);
      assert_eq!(colour("blue"), None);
      assert_eq!(colour(""), None);
      assert_eq!(argb(0x89_B4_FA), 0xFF89_B4FA);
   }
}
