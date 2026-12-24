//! AITranslate's plain parts, as in TestCord's plugin: which free models may be used,
//! whether a message needs rewriting at all, and the shapes of the requests. The
//! network call itself lives in the plugin. Script checks use Unicode block ranges
//! as an stand-in for the original's script property.

/// The model used when the saved one is not a free OpenCode Zen model.
pub const DEFAULT_MODEL: &str = "big-pickle";
/// The chat completions address for OpenCode Zen.
pub const ENDPOINT: &str = "https://opencode.ai/zen/v1/chat/completions";
/// How long a rate-limited model rests, in milliseconds.
pub const RATE_LIMIT_MS: u64 = 60_000;

fn has_free_token(model: &str) -> bool {
   let delimiters = ['-', '_', '/', ':', '.'];
   let parts: Vec<&str> = model.split(delimiters).collect();
   parts.contains(&"free")
}

fn has_not_free_token(model: &str) -> bool {
   let cleaned: String = model
      .chars()
      .filter(|letter| !matches!(letter, '-' | '_' | '/' | ':' | '.'))
      .collect();
   cleaned.contains("notfree")
}

/// Whether `model` is a free OpenCode Zen model, by the original's name rules.
#[must_use]
pub fn is_free_model(model: &str) -> bool {
   let normalized = model.trim().to_lowercase();
   if normalized.is_empty() || has_not_free_token(&normalized) {
      return false;
   }
   normalized == DEFAULT_MODEL || has_free_token(&normalized)
}

/// The model to actually call: the saved one when free, else the default.
#[must_use]
pub fn configured_model(model: &str) -> String {
   if is_free_model(model) {
      model.trim().to_owned()
   } else {
      DEFAULT_MODEL.to_owned()
   }
}

/// What a target language needs: the script its letters live in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
   Chinese,
   Japanese,
   Korean,
   Cyrillic,
   Arabic,
   Hebrew,
   Thai,
   Devanagari,
   Bengali,
   Greek,
   Unknown,
}

fn target_script(language: &str) -> Script {
   let lower = language.to_lowercase();
   if lower.contains("chinese") {
      Script::Chinese
   } else if lower.contains("japanese") {
      Script::Japanese
   } else if lower.contains("korean") {
      Script::Korean
   } else if lower.contains("cyrillic") || lower.contains("russian") || lower.contains("ukrainian") || lower.contains("bulgarian") || lower.contains("serbian") {
      Script::Cyrillic
   } else if lower.contains("arabic") || lower.contains("persian") || lower.contains("urdu") {
      Script::Arabic
   } else if lower.contains("hebrew") {
      Script::Hebrew
   } else if lower.contains("thai") {
      Script::Thai
   } else if lower.contains("devanagari") || lower.contains("hindi") {
      Script::Devanagari
   } else if lower.contains("bengali") {
      Script::Bengali
   } else if lower.contains("greek") {
      Script::Greek
   } else {
      Script::Unknown
   }
}

fn in_script(letter: char, script: Script) -> bool {
   let code = letter as u32;
   match script {
      Script::Chinese => (0x3400..=0x4DBF).contains(&code) || (0x4E00..=0x9FFF).contains(&code),
      Script::Japanese => {
         (0x3040..=0x309F).contains(&code) || (0x30A0..=0x30FF).contains(&code) || (0x4E00..=0x9FFF).contains(&code)
      },
      Script::Korean => (0x1100..=0x11FF).contains(&code) || (0x3130..=0x318F).contains(&code) || (0xAC00..=0xD7AF).contains(&code),
      Script::Cyrillic => (0x0400..=0x04FF).contains(&code) || (0x0500..=0x052F).contains(&code),
      Script::Arabic => {
         (0x0600..=0x06FF).contains(&code)
            || (0x0750..=0x077F).contains(&code)
            || (0xFB50..=0xFDFF).contains(&code)
            || (0xFE70..=0xFEFF).contains(&code)
      },
      Script::Hebrew => (0x0590..=0x05FF).contains(&code),
      Script::Thai => (0x0E00..=0x0E7F).contains(&code),
      Script::Devanagari => (0x0900..=0x097F).contains(&code),
      Script::Bengali => (0x0980..=0x09FF).contains(&code),
      Script::Greek => (0x0370..=0x03FF).contains(&code) || (0x1F00..=0x1FFF).contains(&code),
      Script::Unknown => false,
   }
}

/// The message with code, emoji, links, mentions and punctuation taken out, leaving
/// the letters whose script decides whether a rewrite is needed.
fn stripped_letters(content: &str) -> Vec<char> {
   let letters: Vec<char> = content.chars().collect();
   let mut out = Vec::new();
   let mut at = 0;
   while at < letters.len() {
      // Fenced code, inline code.
      if letters[at..].starts_with(&['`', '`', '`']) {
         at += 3;
         while at + 2 < letters.len() && letters[at..at + 3] != ['`', '`', '`'] {
            at += 1;
         }
         at = (at + 3).min(letters.len());
         continue;
      }
      if letters[at] == '`' {
         at += 1;
         while at < letters.len() && letters[at] != '`' && letters[at] != '\n' {
            at += 1;
         }
         at = (at + 1).min(letters.len());
         continue;
      }
      // Links.
      let rest: String = letters[at..].iter().take(24).collect();
      let lower = rest.to_lowercase();
      let mut skipped_link = false;
      for scheme in ["https://", "http://", "discord://", "cdn.discordapp.com/", "media.discordapp.net/"] {
         if lower.starts_with(scheme) {
            while at < letters.len() && !letters[at].is_whitespace() {
               at += 1;
            }
            skipped_link = true;
            break;
         }
      }
      if skipped_link {
         continue;
      }
      // Custom emoji and mentions: <…digits…> shapes.
      if letters[at] == '<' {
         let mut end = at + 1;
         while end < letters.len() && letters[end] != '>' && letters[end] != '\n' {
            end += 1;
         }
         if end < letters.len() && letters[end] == '>' && end > at + 1 {
            at = end + 1;
            continue;
         }
      }
      let letter = letters[at];
      let code = letter as u32;
      let emoji = (0x1F300..=0x1FAFF).contains(&code)
         || (0x2600..=0x27BF).contains(&code)
         || (0x1F1E6..=0x1F1FF).contains(&code)
         || (0x1F3FB..=0x1F3FF).contains(&code)
         || code == 0x200D
         || code == 0x20E3
         || matches!(code, 0xFE0E | 0xFE0F);
      if letter.is_alphabetic() && !emoji {
         out.push(letter);
      }
      at += 1;
   }
   out
}

/// Whether an outgoing message should be rewritten: it has letters, and at least one
/// sits outside the target language's script (any letter counts for script-less targets).
#[must_use]
pub fn should_translate(content: &str, target_language: &str, enabled: bool) -> bool {
   if !enabled {
      return false;
   }
   let letters = stripped_letters(content);
   if letters.is_empty() {
      return false;
   }
   let script = target_script(target_language);
   if matches!(script, Script::Unknown) {
      return true;
   }
   letters.iter().any(|letter| !in_script(*letter, script))
}

/// The toggle-toasts and status lines, worded as the original words them.
#[must_use]
pub fn toggle_label(enabled: bool) -> &'static str {
   if enabled {
      "AI outgoing translate is on. Messages will be sent to OpenCode Zen."
   } else {
      "AI outgoing translate is off."
   }
}

/// The cooling-down line, with the wait rounded up to whole seconds.
#[must_use]
pub fn rate_limit_line(retry_ms: u64) -> String {
   format!("AI Translate is cooling down. Try again in {} seconds.", retry_ms.div_ceil(1000))
}

fn escaped(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out
}

/// The JSON body for one translation request, with generation controls when asked.
#[must_use]
pub fn chat_body(text: &str, target_language: &str, model: &str, system_prompt: &str, with_controls: bool) -> String {
   let system = system_prompt.replace("{{target_language}}", target_language);
   let user = format!("Message to rewrite in {target_language}:\n{text}");
   let controls = if with_controls {
      ",\"temperature\":1,\"reasoning_effort\":\"none\""
   } else {
      ""
   };
   format!(
      "{{\"model\":\"{}\",\"messages\":[{{\"role\":\"system\",\"content\":\"{}\"}},{{\"role\":\"user\",\"content\":\"{}\"}}]{}}}",
      escaped(model),
      escaped(&system),
      escaped(&user),
      controls
   )
}

/// Whether a failed answer is the service refusing the generation controls, so one
/// retry without them is worth it, by the original's word lists.
#[must_use]
pub fn retry_without_controls(error_body: &str) -> bool {
   let lower = error_body.to_lowercase();
   let mentions = ["temperature", "reasoning_effort", "extra_body", "thinking_config", "thinking_budget", "include_thoughts"]
      .iter()
      .any(|word| lower.contains(word));
   let rejects = ["unsupported", "not supported", "unknown", "unrecognized", "invalid parameter", "extra fields"]
      .iter()
      .any(|word| lower.contains(word));
   mentions && rejects
}

/// Leading reasoning blocks stripped from an answer, as in the original.
#[must_use]
pub fn strip_reasoning(text: &str) -> String {
   let mut out = text;
   for tag in ["thought", "thinking", "think", "analysis"] {
      let open = format!("<{tag}>");
      let close = format!("</{tag}>");
      let mut lower = out.to_owned();
      lower.make_ascii_lowercase();
      if let Some(start) = lower.find(&open)
         && let Some(end) = lower[start..].find(&close)
      {
         let after = start + end + close.len();
         out = out[after..].trim_start();
      }
   }
   out.trim().to_owned()
}

/// The cache key for a translation: the text with its model, target and prompt.
#[must_use]
pub fn cache_key(text: &str, model: &str, target_language: &str, system_prompt: &str) -> String {
   format!("{text}\u{1f}{}\u{1f}{target_language}\u{1f}{system_prompt}", model.trim())
}

/// The JSON body that posts the rewritten message.
#[must_use]
pub fn body(content: &str) -> String {
   format!("{{\"content\":\"{}\",\"tts\":false,\"flags\":0}}", escaped(content))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn free_models() {
      assert!(is_free_model("big-pickle"));
      assert!(is_free_model("deepseek-v4-flash-free"));
      assert!(is_free_model("some/free-model"));
      assert!(!is_free_model("gpt-5"));
      assert!(!is_free_model("model-not-free"));
      assert!(!is_free_model(""));
      assert_eq!(configured_model("gpt-5"), "big-pickle");
      assert_eq!(configured_model("deepseek-v4-flash-free"), "deepseek-v4-flash-free");
   }

   #[test]
   fn who_gets_rewritten() {
      assert!(should_translate("hello there", "Chinese (Simplified)", true));
      assert!(!should_translate("你好世界", "Chinese (Simplified)", true));
      assert!(should_translate("你好，hello", "Chinese (Simplified)", true));
      assert!(!should_translate("hello", "Chinese (Simplified)", false));
      assert!(!should_translate("```\ncode only\n```", "Chinese (Simplified)", true));
      assert!(!should_translate("`inline code`", "Chinese (Simplified)", true));
      assert!(!should_translate("https://example.com/path", "Chinese (Simplified)", true));
      assert!(!should_translate("<@123> <#456>", "Chinese (Simplified)", true));
      assert!(!should_translate("😊😊", "Chinese (Simplified)", true));
      assert!(should_translate("こんにちは", "Chinese (Simplified)", true));
      assert!(!should_translate("こんにちは", "Japanese", true));
      assert!(should_translate("hello", "Spanish", true));
      assert!(should_translate("привет", "English", true));
      assert!(!should_translate("привет", "Russian", true));
   }

   #[test]
   fn requests_and_answers() {
      let with = chat_body("hi", "French", "big-pickle", "Write in {{target_language}}.", true);
      assert!(with.contains("\"temperature\":1"));
      assert!(with.contains("Write in French."));
      assert!(with.contains("Message to rewrite in French:\\nhi"));
      let without = chat_body("hi", "French", "big-pickle", "p", false);
      assert!(!without.contains("temperature"));
      assert!(retry_without_controls("{\"error\":{\"message\":\"'temperature' is an unsupported parameter\"}}"));
      assert!(!retry_without_controls("{\"error\":{\"message\":\"bad key\"}}"));
      assert_eq!(strip_reasoning("<think>secret</think>Bonjour"), "Bonjour");
      assert_eq!(strip_reasoning("Bonjour"), "Bonjour");
      assert_eq!(toggle_label(true).contains("OpenCode Zen"), true);
      assert!(rate_limit_line(1500).contains("2 seconds"));
      assert_ne!(cache_key("a", "m", "French", "p"), cache_key("a", "m", "German", "p"));
   }
}
