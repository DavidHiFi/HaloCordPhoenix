//! The prompt, the request body and the message limits, kept free of the SDK.

pub const DEFAULT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
pub const DEFAULT_MODEL: &str = "llama-3.3-70b-versatile";
pub const DEFAULT_PROMPT: &str = "You are a helpful assistant that summarizes Discord chat \
                                  conversations. Be concise and factual.";
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
   Short,
   Medium,
   Detailed,
}

impl Style {
   pub fn parse(text: &str) -> Self {
      match text.trim().to_ascii_lowercase().as_str() {
         "short" | "s" | "brief" => Self::Short,
         "detailed" | "exact" | "long" | "d" => Self::Detailed,
         _ => Self::Medium,
      }
   }

   fn instruction(self) -> &'static str {
      match self {
         Self::Short => {
            "Provide a brief 2-3 sentence summary highlighting only the most important points."
         },
         Self::Medium => {
            "Provide a concise but complete summary covering the main topics, decisions, and \
             outcomes."
         },
         Self::Detailed => {
            "Provide a detailed, thorough summary covering all topics discussed, key decisions, \
             notable quotes, and outcomes. Be comprehensive."
         },
      }
   }
}

/// How many messages to read: 100 when not given, kept between 10 and 500.
pub fn limit(asked: Option<i64>) -> usize {
   usize::try_from(asked.unwrap_or(100).clamp(10, 500)).unwrap_or(100)
}

/// The oldest message id inside the last `hours`, from `now` in milliseconds.
pub fn cutoff(now: u64, hours: i64) -> Option<u64> {
   let hours = u64::try_from(hours).ok().filter(|hours| *hours > 0)?;
   let since = now.saturating_sub(hours.saturating_mul(3_600_000));
   Some(since.saturating_sub(DISCORD_EPOCH) << 22)
}

/// One log line: `[2026-12-11 09:30] name: text`.
pub fn line(timestamp: &str, author: &str, content: &str) -> String {
   let time = timestamp.get(..16).unwrap_or(timestamp).replacen('T', " ", 1);
   let content = if content.trim().is_empty() { "(no text)" } else { content };
   format!("[{time}] {author}: {content}")
}

pub fn user_prompt(log: &str, style: Style, channel: &str, person: Option<&str>) -> String {
   let filter = match person {
      Some(name) => format!("Only messages from {name} are included."),
      None => "All messages from all users are included.".to_owned(),
   };
   format!(
      "Summarize the following Discord chat from #{channel}.\n{filter}\nSummary style: {}\nChat \
       log:\n{log}\nProvide your summary now.",
      style.instruction()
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
pub fn chat_body(model: &str, system: &str, user: &str, temperature: f64, tokens: f64) -> String {
   let temperature = if temperature.is_finite() { temperature.clamp(0.0, 1.0) } else { 0.3 };
   let tokens = if tokens.is_finite() { tokens.clamp(100.0, 8000.0).round() } else { 2000.0 };
   format!(
      "{{\"model\":{},\"temperature\":{temperature},\"max_tokens\":{tokens},\"messages\":[{{\
       \"role\":\"system\",\"content\":{}}},{{\"role\":\"user\",\"content\":{}}}]}}",
      quote(model),
      quote(system),
      quote(user)
   )
}

/// Discord replies stop at 2000 characters, so long summaries are cut at a line end.
pub fn fit(text: &str, room: usize) -> String {
   if text.chars().count() <= room {
      return text.to_owned();
   }
   let cut: String = text.chars().take(room.saturating_sub(2)).collect();
   let end = cut.rfind('\n').filter(|at| *at > cut.len() / 2).unwrap_or(cut.len());
   format!("{}\n…", &cut[..end])
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn styles_and_limits() {
      assert_eq!(Style::parse("Short"), Style::Short);
      assert_eq!(Style::parse("exact"), Style::Detailed);
      assert_eq!(Style::parse(""), Style::Medium);
      assert_eq!(limit(None), 100);
      assert_eq!(limit(Some(3)), 10);
      assert_eq!(limit(Some(9000)), 500);
      assert_eq!(cutoff(DISCORD_EPOCH + 7_200_000, 1), Some(3_600_000 << 22));
      assert_eq!(cutoff(1, 0), None);
   }

   #[test]
   fn prompt_and_body() {
      assert_eq!(line("2026-12-11T09:30:12.000Z", "Ana", ""), "[2026-12-11 09:30] Ana: (no text)");
      let prompt = user_prompt("[x] a: b", Style::Short, "general", Some("Ana"));
      assert!(prompt.contains("#general") && prompt.contains("Only messages from Ana"));
      let body = chat_body("m", "s", "u", 5.0, 10.0);
      assert!(body.contains("\"temperature\":1,") && body.contains("\"max_tokens\":100,"));
      assert_eq!(fit("short", 10), "short");
      assert!(fit(&"line\n".repeat(900), 2000).chars().count() <= 2000);
   }
}
