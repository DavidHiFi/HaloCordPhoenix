//! Picks and formats the pronouns shown beside a name.

/// The server's pronouns when set, else the account's.
pub fn pick<'a>(server: Option<&'a str>, global: Option<&'a str>) -> Option<&'a str> {
   server.filter(|text| !text.trim().is_empty()).or(global)
}

/// Trims, joins lines, and lowercases when asked. None when nothing is left.
pub fn format(pronouns: &str, lowercase: bool) -> Option<String> {
   let joined: String = pronouns.trim().split('\n').filter(|line| !line.is_empty()).collect();
   if joined.is_empty() {
      return None;
   }
   Some(if lowercase { joined.to_lowercase() } else { joined })
}

/// The text drawn: `• she/her`, or the pronouns alone with no separator.
pub fn label(separator: &str, pronouns: &str) -> String {
   let separator = separator.trim();
   if separator.is_empty() {
      pronouns.to_owned()
   } else {
      format!("{separator} {pronouns}")
   }
}

/// `#rrggbb` or `rrggbb` as opaque ARGB.
pub fn color(text: &str) -> Option<u32> {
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
   fn server_pronouns_win() {
      assert_eq!(pick(Some("they/them"), Some("he/him")), Some("they/them"));
      assert_eq!(pick(Some(" "), Some("he/him")), Some("he/him"));
      assert_eq!(pick(None, Some("he/him")), Some("he/him"));
      assert_eq!(pick(None, None), None);
   }

   #[test]
   fn formats() {
      assert_eq!(format(" She/Her \n", true).as_deref(), Some("she/her"));
      assert_eq!(format("She/\n\nHer", false).as_deref(), Some("She/Her"));
      assert_eq!(format("  ", true), None);
   }

   #[test]
   fn labels() {
      assert_eq!(label("•", "he/him"), "• he/him");
      assert_eq!(label("", "he/him"), "he/him");
   }

   #[test]
   fn colors() {
      assert_eq!(color("#949ba4"), Some(0xFF94_9BA4));
      assert_eq!(color(""), None);
      assert_eq!(color("red"), None);
   }
}
