//! Builds the chat request and trims the answer, with no Sunbird calls, so it tests on the host.

use std::fmt::Write as _;

/// Discord's limit for one message, in UTF-16 units.
const MESSAGE_LIMIT: usize = 2000;

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if u32::from(letter) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(letter));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

pub struct Ask<'a> {
   pub model:       &'a str,
   pub system:      &'a str,
   pub prompt:      &'a str,
   pub max_tokens:  u32,
   pub temperature: f64,
}

/// The body for an OpenAI-style `chat/completions` request.
#[must_use]
pub fn body(ask: &Ask<'_>) -> String {
   let mut messages = Vec::new();
   if !ask.system.trim().is_empty() {
      messages.push(format!("{{\"role\":\"system\",\"content\":{}}}", quote(ask.system)));
   }
   messages.push(format!("{{\"role\":\"user\",\"content\":{}}}", quote(ask.prompt)));
   format!(
      "{{\"model\":{},\"messages\":[{}],\"max_tokens\":{},\"temperature\":{}}}",
      quote(ask.model),
      messages.join(","),
      ask.max_tokens.clamp(1, 16_384),
      (ask.temperature.clamp(0.0, 2.0) * 100.0).round() / 100.0
   )
}

/// The `chat/completions` address under `base`, which may already end in it.
#[must_use]
pub fn endpoint(base: &str) -> Option<String> {
   let base = base.trim().trim_end_matches('/');
   if !(base.starts_with("https://") || base.starts_with("http://")) {
      return None;
   }
   Some(if base.ends_with("/chat/completions") { base.to_owned() } else { format!("{base}/chat/completions") })
}

/// Whether `key` can work with the service at `base`. OpenAI's own keys have a known shape; other
/// services take whatever they like.
#[must_use]
pub fn usable(key: &str, base: &str) -> bool {
   let key = key.trim();
   if base.trim().starts_with("https://api.openai.com") {
      return key.starts_with("sk-") && key.len() > 20;
   }
   !key.is_empty()
}

/// What went wrong when the service answered `status`, with its own words when it gave some.
#[must_use]
pub fn refusal(status: u16, why: Option<&str>) -> String {
   let why = why.or(match status {
      401 => Some("Invalid or expired API key"),
      429 => Some("Rate limit reached, please try again later"),
      _ => None,
   });
   why.map_or_else(|| format!("API Error ({status})"), |why| format!("API Error ({status}): {why}"))
}

/// `text` cut to fit one Discord message, with a note when it was cut.
#[must_use]
pub fn fit(text: &str) -> String {
   let text = text.trim();
   if text.encode_utf16().count() <= MESSAGE_LIMIT {
      return text.to_owned();
   }
   let note = "\n… (cut to fit one message)";
   let room = MESSAGE_LIMIT - note.encode_utf16().count();
   let mut out = String::new();
   let mut used = 0;
   for letter in text.chars() {
      used += letter.len_utf16();
      if used > room {
         break;
      }
      out.push(letter);
   }
   out.push_str(note);
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_the_request() {
      let ask = Ask {
         model:       "gpt-4o-mini",
         system:      "Be brief",
         prompt:      "Say \"hi\"\n",
         max_tokens:  0,
         temperature: 0.7,
      };
      assert_eq!(
         body(&ask),
         "{\"model\":\"gpt-4o-mini\",\"messages\":[{\"role\":\"system\",\"content\":\"Be brief\"},{\"role\":\"user\",\"content\":\"Say \\\"hi\\\"\\n\"}],\"max_tokens\":1,\"temperature\":0.7}"
      );
      let bare = Ask {
         system: " ",
         ..ask
      };
      assert!(!body(&bare).contains("system"));
   }

   #[test]
   fn finds_the_endpoint() {
      assert_eq!(endpoint("https://api.openai.com/v1/").as_deref(), Some("https://api.openai.com/v1/chat/completions"));
      assert_eq!(endpoint("http://localhost:11434/v1/chat/completions").as_deref(), Some("http://localhost:11434/v1/chat/completions"));
      assert_eq!(endpoint("ftp://x"), None);
   }

   #[test]
   fn checks_the_key() {
      let openai = "https://api.openai.com/v1";
      assert!(usable("sk-proj-12345678901234567890", openai));
      assert!(!usable("sk-short", openai));
      assert!(!usable("12345678901234567890123456", openai));
      assert!(usable("ollama", "http://localhost:11434/v1"));
      assert!(!usable(" ", "http://localhost:11434/v1"));
   }

   #[test]
   fn says_what_went_wrong() {
      assert_eq!(refusal(500, None), "API Error (500)");
      assert_eq!(refusal(401, None), "API Error (401): Invalid or expired API key");
      assert_eq!(refusal(429, Some("Slow down")), "API Error (429): Slow down");
   }

   #[test]
   fn long_answers_are_cut() {
      assert_eq!(fit(" short "), "short");
      let long = "a".repeat(3000);
      let cut = fit(&long);
      assert_eq!(cut.encode_utf16().count(), MESSAGE_LIMIT);
      assert!(cut.ends_with("(cut to fit one message)"));
   }
}
