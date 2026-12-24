//! The prompt, the request body and the checks on the answer, kept free of the SDK.

pub const DEFAULT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
pub const DEFAULT_MODEL: &str = "llama-3.1-8b-instant";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intensity {
   Soft,
   Normal,
   Extra,
}

pub fn system_prompt(intensity: Intensity, tilde: bool) -> String {
   let level = match intensity {
      Intensity::Soft => "Keep it lightly tsundere, warm, and natural.",
      Intensity::Normal => {
         "Make it clearly tsundere with cute denial, mild teasing, and a caring undertone."
      },
      Intensity::Extra => {
         "Make it very tsundere with dramatic denial, teasing, and cute flustered wording while \
          staying friendly."
      },
   };
   let tilde = if tilde {
      "Use a trailing ~ sometimes when it sounds natural."
   } else {
      "Do not add trailing tildes."
   };
   format!(
      "Rewrite Discord messages into a cute tsundere voice. Preserve the user's meaning, \
       language, mentions, links, emojis, and formatting. Do not answer the message. Do not add \
       explanations, labels, quotes, or markdown fences. Keep it about the same length. Avoid \
       sexual, threatening, or hateful wording. {level} {tilde}"
   )
}

pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// An OpenAI-style chat request body.
pub fn chat_body(model: &str, system: &str, user: &str) -> String {
   format!(
      "{{\"model\":{},\"temperature\":0.85,\"max_tokens\":300,\"messages\":[{{\"role\":\
       \"system\",\"content\":{}}},{{\"role\":\"user\",\"content\":{}}}]}}",
      quote(model),
      quote(system),
      quote(user)
   )
}

/// Only plain messages are rewritten. Code blocks and empty messages go out as typed.
pub fn worth_rewriting(text: &str) -> bool {
   !text.trim().is_empty() && !text.contains('`')
}

/// Strips fences and wrapping quotes the model adds anyway.
pub fn clean(text: &str) -> String {
   let mut text = text.trim();
   if let Some(rest) = text.strip_prefix("```") {
      text = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric()).trim_start();
   }
   text = text.strip_suffix("```").unwrap_or(text).trim();
   if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
      text = &text[1..text.len() - 1];
   }
   text.trim().to_owned()
}

/// The rewrite, or the original when the rewrite is empty or far too long.
pub fn accept(original: &str, rewritten: &str) -> String {
   let cleaned = clean(rewritten);
   let chars = cleaned.chars().count();
   if cleaned.is_empty() || chars > 1900 || chars > original.chars().count() * 3 {
      original.to_owned()
   } else {
      cleaned
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn prompts_and_body() {
      assert!(system_prompt(Intensity::Extra, true).contains("dramatic denial"));
      assert!(system_prompt(Intensity::Soft, false).ends_with("Do not add trailing tildes."));
      let body = chat_body("m", "sys", "say \"hi\"\n");
      assert!(body.starts_with("{\"model\":\"m\""));
      assert!(body.contains("\"content\":\"say \\\"hi\\\"\\n\""));
      assert!(body.contains("\"role\":\"system\""));
   }

   #[test]
   fn checks_answers() {
      assert!(worth_rewriting("hello"));
      assert!(!worth_rewriting("  "));
      assert!(!worth_rewriting("see `code`"));
      assert_eq!(clean("```text\nIt's not like I care~\n```"), "It's not like I care~");
      assert_eq!(clean("\"Hmph.\""), "Hmph.");
      assert_eq!(accept("hi", ""), "hi");
      assert_eq!(accept("hi", "this is much too long"), "hi");
      assert_eq!(accept("hello there", "H-hello~"), "H-hello~");
   }
}
