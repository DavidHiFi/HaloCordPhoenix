//! Idle Page's colour setting. Std only, so it tests on the host.

/// The original page's text colour.
pub const DEFAULT_TEXT: u32 = 0xFFB4_F9F8;

/// `#rrggbb` or `rrggbb` as an opaque ARGB colour.
#[must_use]
pub fn argb(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   if hex.len() != 6 {
      return None;
   }
   u32::from_str_radix(hex, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_hex() {
      assert_eq!(argb("#b4f9f8"), Some(DEFAULT_TEXT));
      assert_eq!(argb("1a1b26"), Some(0xFF1A_1B26));
      assert_eq!(argb("#fff"), None);
      assert_eq!(argb("nope!!"), None);
   }
}
