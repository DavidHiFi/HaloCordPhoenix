//! Pure helpers for Restart Button, kept apart so they can be tested without the host.

/// The key for the shortcut setting, upper-cased, or `None` when it is not one letter or digit.
pub fn shortcut_key(text: &str) -> Option<String> {
   let text = text.trim();
   let mut chars = text.chars();
   let key = chars.next()?;
   if chars.next().is_some() || !key.is_ascii_alphanumeric() {
      return None;
   }
   Some(key.to_ascii_uppercase().to_string())
}

/// The Mana icon name to draw, falling back to `Refresh` when the setting is empty.
pub fn icon_name(text: &str) -> String {
   let text = text.trim();
   if text.is_empty() { "Refresh".to_owned() } else { text.to_owned() }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn takes_one_letter_or_digit() {
      assert_eq!(shortcut_key(" r "), Some("R".to_owned()));
      assert_eq!(shortcut_key("5"), Some("5".to_owned()));
      assert_eq!(shortcut_key("RR"), None);
      assert_eq!(shortcut_key(""), None);
      assert_eq!(shortcut_key("/"), None);
   }

   #[test]
   fn falls_back_to_the_refresh_icon() {
      assert_eq!(icon_name("  "), "Refresh");
      assert_eq!(icon_name("Retry"), "Retry");
   }
}
