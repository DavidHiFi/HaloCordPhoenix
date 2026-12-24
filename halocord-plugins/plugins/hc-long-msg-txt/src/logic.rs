//! Turning a message over Discord's limit into a text file.

/// Discord counts a message's length in UTF-16 units.
#[must_use]
pub fn length(text: &str) -> usize {
   text.encode_utf16().count()
}

#[must_use]
pub const fn limit(nitro: bool) -> usize {
   if nitro { 4000 } else { 2000 }
}

/// The file's name: the setting with anything Windows or Discord refuses taken out, and `.txt`.
#[must_use]
pub fn file_name(base: &str) -> String {
   let base = base.trim().trim_end_matches(".txt");
   let safe: String = base.chars().map(|letter| if letter.is_control() || "\\/:*?\"<>|".contains(letter) { '_' } else { letter }).collect();
   let safe = safe.trim().trim_matches('.');
   let safe = if safe.is_empty() { "message" } else { safe };
   format!("{}.txt", safe.chars().take(100).collect::<String>().trim_end())
}

fn json_string(text: &str, out: &mut String) {
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", letter as u32)),
         letter => out.push(letter),
      }
   }
   out.push('"');
}

/// The `payload_json` part: the caption, if any, and the one file's name.
#[must_use]
pub fn payload(caption: &str, file_name: &str) -> String {
   let mut out = String::from("{\"content\":");
   json_string(caption.trim(), &mut out);
   out.push_str(",\"attachments\":[{\"id\":0,\"filename\":");
   json_string(file_name, &mut out);
   out.push_str("}]}");
   out
}

/// Seconds Discord asked to wait in a 429 answer.
#[must_use]
pub fn retry_after(body: &str) -> Option<f64> {
   let start = body.find("\"retry_after\"")?;
   let tail = body[start + 13..].trim_start_matches([' ', ':']);
   let number: String = tail.chars().take_while(|letter| letter.is_ascii_digit() || *letter == '.').collect();
   number.parse::<f64>().ok().filter(|secs| secs.is_finite() && *secs >= 0.0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lengths() {
      assert_eq!(length("ab"), 2);
      assert_eq!(length("😀"), 2);
      assert_eq!(limit(false), 2000);
      assert_eq!(limit(true), 4000);
   }

   #[test]
   fn names() {
      assert_eq!(file_name("message"), "message.txt");
      assert_eq!(file_name(" notes.txt "), "notes.txt");
      assert_eq!(file_name("a/b:c"), "a_b_c.txt");
      assert_eq!(file_name("  ..  "), "message.txt");
   }

   #[test]
   fn payloads() {
      assert_eq!(payload("", "message.txt"), r#"{"content":"","attachments":[{"id":0,"filename":"message.txt"}]}"#);
      assert_eq!(payload(" see \"this\"\n", "a.txt"), r#"{"content":"see \"this\"","attachments":[{"id":0,"filename":"a.txt"}]}"#);
   }

   #[test]
   fn retry() {
      assert_eq!(retry_after(r#"{"retry_after": 0.5}"#), Some(0.5));
      assert_eq!(retry_after("{}"), None);
   }
}
