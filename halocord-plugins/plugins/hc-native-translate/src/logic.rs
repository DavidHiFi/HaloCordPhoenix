//! The "native speaker" look and Google's free web translator address.

/// Lower case, with full stops and commas taken out, the way TestCord's NativeTranslate writes.
pub fn native(text: &str) -> String {
   text.to_lowercase().chars().filter(|ch| *ch != '.' && *ch != ',').collect()
}

/// `text` made safe for a URL query value.
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// A language code from the settings, or `fallback` when it is empty or odd.
pub fn language(code: &str, fallback: &str) -> String {
   let code = code.trim();
   if code.is_empty() || code.len() > 10 || !code.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
      fallback.to_owned()
   } else {
      code.to_owned()
   }
}

/// The keyless Google Translate address for one request.
pub fn google_url(from: &str, to: &str, text: &str) -> String {
   format!(
      "https://translate.googleapis.com/translate_a/single?client=gtx&dj=1&dt=t&sl={}&tl={}&q={}",
      encode(&language(from, "auto")),
      encode(&language(to, "en")),
      encode(text)
   )
}

/// The line shown under a translated message.
pub fn line(text: &str, source: &str) -> String {
   if source.is_empty() { format!("Translated: {text}") } else { format!("Translated from {source}: {text}") }
}

/// Whether a message the user is sending should go through the translator.
pub fn worth_sending(text: &str) -> bool {
   let text = text.trim();
   !text.is_empty() && !text.starts_with('/')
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
   fn native_style() {
      assert_eq!(native("Hello, World. How Are You?"), "hello world how are you?");
      assert_eq!(native("ÉTÉ."), "été");
   }

   #[test]
   fn urls() {
      assert_eq!(encode("a b&c/é"), "a%20b%26c%2F%C3%A9");
      assert_eq!(
         google_url("", "de", "hi there"),
         "https://translate.googleapis.com/translate_a/single?client=gtx&dj=1&dt=t&sl=auto&tl=de&q=hi%20there"
      );
      assert_eq!(language("x&y", "en"), "en");
      assert_eq!(language(" pt-BR ", "en"), "pt-BR");
   }

   #[test]
   fn sending() {
      assert!(worth_sending("hola"));
      assert!(!worth_sending("  "));
      assert!(!worth_sending("/shrug"));
   }

   #[test]
   fn lines() {
      assert_eq!(line("hi", "fr"), "Translated from fr: hi");
      assert_eq!(line("hi", ""), "Translated: hi");
      assert_eq!(json_string("a\"b"), "\"a\\\"b\"");
   }
}
