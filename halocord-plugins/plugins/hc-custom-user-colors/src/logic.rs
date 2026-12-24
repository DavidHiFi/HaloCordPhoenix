//! Colour parsing, the preset list and the saved map, kept free of the host so it tests on its own.

use std::collections::BTreeMap;

/// Most people a colour is kept for.
pub const MOST_PEOPLE: usize = 5000;
/// Most preset colours on the menu.
pub const MOST_PRESETS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
   Dot,
   Square,
   Bar,
}

/// Reads `#rgb`, `#rrggbb`, `rgb` or `rrggbb` into 0xRRGGBB.
pub fn parse_hex(text: &str) -> Option<u32> {
   let digits = text.trim().trim_start_matches('#');
   if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
      return None;
   }
   match digits.len() {
      6 => u32::from_str_radix(digits, 16).ok(),
      3 => {
         let wide: String = digits.chars().flat_map(|c| [c, c]).collect();
         u32::from_str_radix(&wide, 16).ok()
      },
      _ => None,
   }
}

pub fn hex(rgb: u32) -> String {
   format!("#{:06x}", rgb & 0xff_ffff)
}

pub fn argb(rgb: u32) -> u32 {
   0xff00_0000 | (rgb & 0xff_ffff)
}

/// The preset colours from the setting, split on commas, spaces or lines, without repeats.
pub fn presets(text: &str) -> Vec<u32> {
   let mut out = Vec::new();
   for rgb in text.split(|c: char| c == ',' || c.is_whitespace()).filter_map(parse_hex) {
      if !out.contains(&rgb) {
         out.push(rgb);
      }
      if out.len() == MOST_PRESETS {
         break;
      }
   }
   out
}

/// The shape drawn after a name. `currentColor` takes the glyph's colour.
pub fn shape_svg(shape: Shape) -> &'static str {
   match shape {
      Shape::Dot => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="6" fill="currentColor"/></svg>"#,
      Shape::Square => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12" rx="3" fill="currentColor"/></svg>"#,
      Shape::Bar => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="18" rx="3" fill="currentColor"/></svg>"#,
   }
}

/// A filled swatch for a menu row, in the colour itself.
pub fn swatch_svg(rgb: u32) -> String {
   format!(
      r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="{}" stroke="#80808080" stroke-width="1"/></svg>"##,
      hex(rgb)
   )
}

/// The saved map as JSON: `{"<user id>": "#rrggbb"}`.
pub fn encode(colors: &BTreeMap<u64, u32>) -> String {
   let fields: Vec<String> = colors.iter().map(|(id, rgb)| format!("\"{id}\":\"{}\"", hex(*rgb))).collect();
   format!("{{{}}}", fields.join(","))
}

/// Saves one colour, refusing a new person once the map is full.
pub fn put(colors: &mut BTreeMap<u64, u32>, user: u64, rgb: u32) -> bool {
   if colors.len() >= MOST_PEOPLE && !colors.contains_key(&user) {
      return false;
   }
   colors.insert(user, rgb);
   true
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_long_and_short_hex() {
      assert_eq!(parse_hex("#ff8800"), Some(0xff8800));
      assert_eq!(parse_hex("FF8800"), Some(0xff8800));
      assert_eq!(parse_hex("#f80"), Some(0xff8800));
      assert_eq!(parse_hex(" #abc "), Some(0xaabbcc));
   }

   #[test]
   fn refuses_bad_hex() {
      assert_eq!(parse_hex(""), None);
      assert_eq!(parse_hex("#ff88"), None);
      assert_eq!(parse_hex("#gg0000"), None);
      assert_eq!(parse_hex("red"), None);
      assert_eq!(parse_hex("+12345"), None);
   }

   #[test]
   fn writes_hex() {
      assert_eq!(hex(0xff8800), "#ff8800");
      assert_eq!(hex(0x0000ff), "#0000ff");
      assert_eq!(argb(0x123456), 0xff12_3456);
   }

   #[test]
   fn presets_split_and_dedupe() {
      assert_eq!(presets("#ff0000, #00ff00\n#f00 nope #0000ff"), vec![0xff0000, 0x00ff00, 0x0000ff]);
      assert!(presets("").is_empty());
   }

   #[test]
   fn presets_stop_at_the_cap() {
      let many: Vec<String> = (0..20).map(|n| format!("#0000{n:02x}")).collect();
      assert_eq!(presets(&many.join(",")).len(), MOST_PRESETS);
   }

   #[test]
   fn encodes_the_map() {
      let mut colors = BTreeMap::new();
      colors.insert(2, 0x00ff00);
      colors.insert(1, 0xff0000);
      assert_eq!(encode(&colors), r##"{"1":"#ff0000","2":"#00ff00"}"##);
      assert_eq!(encode(&BTreeMap::new()), "{}");
   }

   #[test]
   fn put_caps_new_people_only() {
      let mut colors: BTreeMap<u64, u32> = (0..MOST_PEOPLE as u64).map(|id| (id, 1)).collect();
      assert!(!put(&mut colors, 999_999, 2));
      assert!(put(&mut colors, 5, 2));
      assert_eq!(colors[&5], 2);
   }

   #[test]
   fn swatch_names_the_colour() {
      assert!(swatch_svg(0xff8800).contains("#ff8800"));
      assert!(shape_svg(Shape::Dot).contains("currentColor"));
   }
}
