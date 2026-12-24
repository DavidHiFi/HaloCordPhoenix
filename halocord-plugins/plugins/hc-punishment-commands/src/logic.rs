//! Building the bot command line and reading the comma lists in the settings.

/// The entries of a comma separated setting, trimmed, blanks dropped.
pub fn listed(value: &str) -> Vec<String> {
   value.split(',').map(str::trim).filter(|entry| !entry.is_empty()).map(str::to_owned).collect()
}

/// The ids in a comma separated setting; anything not a number is skipped.
pub fn ids(value: &str) -> Vec<u64> {
   listed(value).iter().filter_map(|entry| entry.parse().ok()).collect()
}

/// `prefix user duration reason`, leaving out the empty parts, like TestCord does.
pub fn line(prefix: &str, user: u64, duration: &str, reason: &str) -> String {
   let user = user.to_string();
   [prefix.trim(), user.as_str(), duration.trim(), reason.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// JSON text for `text` as a string.
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lists() {
      assert_eq!(listed(" 10m, 1h ,,6h "), vec!["10m", "1h", "6h"]);
      assert!(listed("").is_empty());
      assert_eq!(ids("1, x, 22"), vec![1, 22]);
   }

   #[test]
   fn lines() {
      assert_eq!(line("+Cg", 42, "1h", "spam"), "+Cg 42 1h spam");
      assert_eq!(line("+Cg", 42, "1h", ""), "+Cg 42 1h");
      assert_eq!(line(" ", 42, "", " "), "42");
   }

   #[test]
   fn strings() {
      assert_eq!(json_string("a \"b\"\n\\"), r#""a \"b\"\n\\""#);
      assert_eq!(json_string("\u{1}"), r#""\u0001""#);
   }
}
