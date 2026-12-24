//! The parts of Quick Msg that need no host: the message body and how long it stays up.

/// Discord's flag for a message that pings nobody.
pub const SUPPRESS_NOTIFICATIONS: u32 = 4096;

/// Discord's longest message for an account without Nitro.
pub const MAX_LENGTH: usize = 2000;

/// The longest a message is left up before it is deleted: ten minutes.
pub const MAX_DELAY_MS: u32 = 600_000;

/// Writes `text` as a JSON string, quotes included.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The body for `POST /channels/{id}/messages`, as the original sent it.
#[must_use]
pub fn message_body(content: &str, silent: bool, nonce: u64) -> String {
   let flags = if silent { SUPPRESS_NOTIFICATIONS } else { 0 };
   format!(
      "{{\"content\":{},\"flags\":{flags},\"nonce\":\"{nonce}\",\"tts\":false}}",
      quote(content)
   )
}

/// Why a message can't go, or `None` when it can.
#[must_use]
pub fn problem(content: &str) -> Option<&'static str> {
   let trimmed = content.trim();
   if trimmed.is_empty() {
      Some("Type something to send")
   } else if trimmed.chars().count() > MAX_LENGTH {
      Some("That is longer than 2000 characters")
   } else {
      None
   }
}

/// Whether the selection from `start` to `end` covers all of `text`.
#[must_use]
pub fn all_selected(text: &str, start: u32, end: u32) -> bool {
   start == 0 && usize::try_from(end).is_ok_and(|end| end == text.len())
}

/// A number setting as a whole count or milliseconds, kept between `min` and `max`.
#[must_use]
pub fn whole(value: f64, min: u32, max: u32) -> u32 {
   if value.is_nan() {
      return min;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let n = value.round().clamp(f64::from(min), f64::from(max)) as u32;
   n
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_whole_numbers() {
      assert_eq!(whole(2.6, 0, 10), 3);
      assert_eq!(whole(-5.0, 1, 10), 1);
      assert_eq!(whole(1e12, 0, 600), 600);
      assert_eq!(whole(f64::NAN, 4, 9), 4);
   }

   #[test]
   fn writes_the_body() {
      assert_eq!(
         message_body("hi \"you\"\n", true, 42),
         "{\"content\":\"hi \\\"you\\\"\\n\",\"flags\":4096,\"nonce\":\"42\",\"tts\":false}"
      );
      assert!(message_body("x", false, 1).contains("\"flags\":0"));
      assert_eq!(quote("\u{1}"), "\"\\u0001\"");
   }

   #[test]
   fn knows_when_everything_is_selected() {
      assert!(all_selected("h\u{e9}", 0, 3));
      assert!(!all_selected("hello", 0, 4));
      assert!(!all_selected("hello", 5, 5));
   }

   #[test]
   fn checks_the_text() {
      assert_eq!(problem("   "), Some("Type something to send"));
      assert_eq!(problem(&"a".repeat(2001)), Some("That is longer than 2000 characters"));
      assert_eq!(problem(&"a".repeat(2000)), None);
      assert_eq!(problem("hello"), None);
   }
}
