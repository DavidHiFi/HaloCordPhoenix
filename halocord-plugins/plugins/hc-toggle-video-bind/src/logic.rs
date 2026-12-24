//! Reading the toggle key people write in the settings.

/// The key name in `text`, without the Ctrl, Shift and Alt switches around it.
/// Accepts the web form (`KeyX`, `Digit3`) and the plain form (`x`, `ctrl+shift+x`).
/// The modifiers themselves come from the separate Require switches, as in the
/// original plugin, so they are dropped here.
#[must_use]
pub fn parse_key(text: &str) -> Option<String> {
   for part in text.split('+') {
      let part = part.trim().to_ascii_lowercase();
      if part.is_empty() || matches!(part.as_str(), "ctrl" | "control" | "shift" | "alt") {
         continue;
      }
      return Some(normalize(&part));
   }
   None
}

/// `keyx` and `digit3` become the key names Sunbird takes (`x`, `3`).
fn normalize(part: &str) -> String {
   for prefix in ["key", "digit"] {
      if let Some(rest) = part.strip_prefix(prefix)
         && rest.len() == 1
      {
         return rest.to_owned();
      }
   }
   part.to_owned()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_every_way_of_writing_the_key() {
      assert_eq!(parse_key("KeyX"), Some("x".to_owned()));
      assert_eq!(parse_key("ctrl+shift+x"), Some("x".to_owned()));
      assert_eq!(parse_key("Digit3"), Some("3".to_owned()));
      assert_eq!(parse_key(" f5 "), Some("f5".to_owned()));
      assert_eq!(parse_key(""), None);
      assert_eq!(parse_key("ctrl+shift"), None);
   }
}
