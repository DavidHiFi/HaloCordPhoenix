//! Stable button identifiers shared by profile import and the desktop renderer.
use std::collections::HashSet;

pub(crate) const MAX_BUTTON_IDS: usize = 128;
pub(crate) const MAX_BUTTON_ID_LEN: usize = 128;

/// Explicit split positions, indexed once when a layout is loaded. More
/// specific action IDs take precedence over their plugin in the renderer.
#[must_use]
pub fn split_positions(inline: &str, above: &str) -> std::collections::HashMap<String, bool> {
   let mut positions = std::collections::HashMap::new();
   // If hand-edited lists conflict, put the button in the wider row.
   for (list, beside) in [(inline, true), (above, false)] {
      if list.len() > MAX_BUTTON_IDS * (MAX_BUTTON_ID_LEN + 2) {
         continue;
      }
      let mut seen = HashSet::new();
      for id in list.split([',', '\n']).map(str::trim) {
         let id = if id == "hc-stereo-mode" {
            "hc-stereo-loader"
         } else {
            id
         };
         if valid_plugin_id(id) && seen.insert(id) {
            positions.insert(id.to_owned(), beside);
            if seen.len() >= MAX_BUTTON_IDS {
               break;
            }
         }
      }
   }
   positions
}

/// A plugin or individual button key that can round-trip through a layout.
#[must_use]
pub fn valid_plugin_id(id: &str) -> bool {
   id.len() <= MAX_BUTTON_ID_LEN
      && id.bytes().any(|byte| byte.is_ascii_alphabetic())
      && id.split('.').all(|part| !part.is_empty())
      && id
         .bytes()
         .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// Parse once when a layout is mounted. Keep the first valid colour for each
/// action. A blank list explicitly clears prior overrides.
#[must_use]
pub fn button_colours(text: &str) -> Option<Vec<(&str, &str, u32)>> {
   if text.len() > MAX_BUTTON_IDS * (MAX_BUTTON_ID_LEN + 16) {
      return None;
   }
   let mut seen = HashSet::new();
   let mut entries = Vec::new();
   for item in text.split([',', '\n']) {
      let Some((id, rgb)) = item.split_once('=') else {
         continue;
      };
      let id = match id.trim() {
         "hc-stereo-mode" => "hc-stereo-loader",
         current => current,
      };
      let rgb = rgb.trim();
      let Some(hex) = rgb.strip_prefix('#') else {
         continue;
      };
      if !valid_plugin_id(id)
         || !matches!(hex.len(), 3 | 6)
         || !hex.bytes().all(|b| b.is_ascii_hexdigit())
      {
         continue;
      }
      let Ok(mut value) = u32::from_str_radix(hex, 16) else {
         continue;
      };
      if !seen.insert(id) {
         continue;
      }
      if hex.len() == 3 {
         value = ((value & 0xF00) << 8 | (value & 0xF0) << 4 | (value & 0xF)) * 17;
      }
      entries.push((id, rgb, 0xFF00_0000 | value));
      if entries.len() == MAX_BUTTON_IDS {
         break;
      }
   }
   (!entries.is_empty() || text.trim().is_empty()).then_some(entries)
}

#[cfg(test)]
mod tests {
   use super::*;
   #[test]
   fn split_positions_preserve_actions_and_stereo_aliases_and_reject_invalid_keys() {
      let values = super::split_positions(
         "hc-stereo-mode, custom.one, hc-better-user-tools.mic,\nnot an ID, ..",
         "hc-better-user-tools.radar, custom.one",
      );
      assert_eq!(values.len(), 4);
      assert!(values["hc-stereo-loader"]);
      assert!(values["hc-better-user-tools.mic"]);
      assert!(!values["hc-better-user-tools.radar"]);
      assert!(!values["custom.one"]);
      assert!(super::split_positions(&"x".repeat(20_000), "").is_empty());
   }

   #[test]
   fn legacy_profile_colour_is_the_same_button() {
      assert_eq!(
         button_colours("hc-stereo-mode=#fee,hc-stereo-loader=#007").unwrap(),
         [("hc-stereo-loader", "#fee", 0xFFFF_EEEE)]
      );
   }
   #[test]
   fn keeps_first_valid_colour_per_button() {
      let input = "a=#g00, a= #AbC ,a=#000000, foo..x=#ada, 42=#f00,\nb.mic=#FFBB11, b.radar=#fff";
      assert_eq!(button_colours(input).unwrap(), [
         ("a", "#AbC", 0xFFAA_BBCC),
         ("b.mic", "#FFBB11", 0xFFFF_BB11),
         ("b.radar", "#fff", 0xFFFF_FFFF)
      ]);
      assert_eq!(button_colours("x=#f123, y=#bbbbbbff, z=#-01"), None);
      assert_eq!(button_colours(" "), Some(Vec::new()));
      assert_eq!(button_colours(&"x=#000,".repeat(3000)), None);
      let many = (0..200)
         .map(|i| format!("x{i}=#000"))
         .collect::<Vec<_>>()
         .join(",");
      assert_eq!(button_colours(&many).unwrap().len(), MAX_BUTTON_IDS);
   }
}
