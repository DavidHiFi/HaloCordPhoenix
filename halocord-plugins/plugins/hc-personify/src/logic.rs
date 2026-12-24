//! Builds the chat request and checks the rewrite before it is sent.

/// Discord's message limit, less room for safety.
pub const MAX_SEND: usize = 2000;

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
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

/// An OpenAI-style chat request with the persona as the system message.
#[must_use]
pub fn request(model: &str, persona: &str, text: &str, temperature: f64) -> String {
   format!(
      r#"{{"model":{},"temperature":{},"max_tokens":512,"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
      quoted(model),
      temperature.clamp(0.0, 2.0),
      quoted(persona),
      quoted(text)
   )
}

/// Whether the text should be left alone: empty, a command or holding a code block.
#[must_use]
pub fn skip(text: &str) -> bool {
   let text = text.trim();
   text.is_empty() || text.starts_with('/') || text.contains("```")
}

/// The rewrite, trimmed and unwrapped from quotes the model added, if it's usable.
#[must_use]
pub fn accept(original: &str, rewrite: &str, max_growth: f64) -> Option<String> {
   let mut text = rewrite.trim();
   for (open, close) in [('"', '"'), ('\u{201c}', '\u{201d}')] {
      if text.len() > 1 && text.starts_with(open) && text.ends_with(close) && !original.trim().starts_with(open) {
         text = text[open.len_utf8()..text.len() - close.len_utf8()].trim();
      }
   }
   let limit = original.chars().count() as f64 * max_growth.max(1.0) + 20.0;
   let count = text.chars().count();
   (count > 0 && count <= MAX_SEND && (max_growth <= 0.0 || count as f64 <= limit)).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_request() {
      assert_eq!(quoted("a \"b\"\n\\"), r#""a \"b\"\n\\""#);
      let body = request("m", "be cute", "hi", 0.7);
      assert_eq!(
         body,
         r#"{"model":"m","temperature":0.7,"max_tokens":512,"messages":[{"role":"system","content":"be cute"},{"role":"user","content":"hi"}]}"#
      );
      assert!(request("m", "p", "t", 9.0).contains("\"temperature\":2,"));
   }

   #[test]
   fn accepts_and_skips() {
      assert!(skip("  "));
      assert!(skip("/shrug"));
      assert!(skip("look ```code```"));
      assert!(!skip("hello"));
      assert_eq!(accept("hello", " \"hewwo!\" ", 3.0).as_deref(), Some("hewwo!"));
      assert_eq!(accept("\"quote\"", "\"quote\"", 3.0).as_deref(), Some("\"quote\""));
      assert_eq!(accept("hi", &"x".repeat(100), 3.0), None);
      assert_eq!(accept("hi", &"x".repeat(100), 0.0).as_deref().map(str::len), Some(100));
      assert_eq!(accept("hi", "", 3.0), None);
   }
}
