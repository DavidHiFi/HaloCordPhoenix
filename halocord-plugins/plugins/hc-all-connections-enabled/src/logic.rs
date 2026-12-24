//! Pure parts of All Connections Enabled, tested on the host.

/// The name a connection gets when Discord had it switched off, or none when
/// it was already usable. `suffix` is what the settings add after the name.
#[must_use]
pub fn marked_name(enabled: Option<bool>, name: &str, suffix: &str) -> Option<String> {
   if enabled == Some(false) {
      (!name.ends_with(suffix)).then(|| format!("{name}{suffix}"))
   } else {
      None
   }
}

/// `text` as a quoted JSON string, for handing back to a parsed value.
#[must_use]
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
         ch if ch.is_control() => {
            out.push_str(&format!("\\u{:04x}", u32::from(ch)));
         },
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
   fn marks_a_switched_off_connection() {
      assert_eq!(
         marked_name(Some(false), "GitHub", " (Disabled)"),
         Some("GitHub (Disabled)".to_owned())
      );
   }

   #[test]
   fn leaves_usable_and_unknown_connections_alone() {
      assert_eq!(marked_name(Some(true), "GitHub", " (Disabled)"), None);
      assert_eq!(marked_name(None, "GitHub", " (Disabled)"), None);
   }

   #[test]
   fn does_not_mark_twice() {
      assert_eq!(marked_name(Some(false), "GitHub (Disabled)", " (Disabled)"), None);
   }

   #[test]
   fn quotes_names_for_json() {
      assert_eq!(json_string("a \"b\" \\ c"), "\"a \\\"b\\\" \\\\ c\"");
      assert_eq!(json_string("plain"), "\"plain\"");
   }
}
