//! What AI Chat decides without the host: the command's words, the chat it remembers and the
//! request it sends.

/// What `/ai` was asked to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
   Ask(String),
   Reset,
   Help,
}

pub const HELP: &str = "Ask anything with `/ai your question`. The answer is only shown to you.\n\
`/ai reset` forgets the chat so far.";

/// Discord shows at most 2000 letters in a reply, so longer answers are cut here.
pub const MAX_REPLY: usize = 1900;

pub fn action(args: &str) -> Action {
   let args = args.trim();
   match args.to_lowercase().as_str() {
      "" | "help" => Action::Help,
      "reset" | "clear" | "forget" | "new" => Action::Reset,
      _ => Action::Ask(args.to_owned()),
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
   pub mine: bool,
   pub text: String,
}

/// The chat so far, kept to the newest `keep` questions and their answers.
#[derive(Default)]
pub struct History {
   pub turns: Vec<Turn>,
}

impl History {
   pub fn push(&mut self, mine: bool, text: String, keep: usize) {
      self.turns.push(Turn { mine, text });
      let most = keep.saturating_mul(2);
      if self.turns.len() > most {
         let extra = self.turns.len() - most;
         self.turns.drain(..extra);
      }
      // A chat never starts with an answer.
      while self.turns.first().is_some_and(|turn| !turn.mine) {
         self.turns.remove(0);
      }
   }

   pub fn clear(&mut self) {
      self.turns.clear();
   }
}

pub fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         letter if u32::from(letter) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", u32::from(letter)));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The OpenAI-style chat request for `turns`, with `system` first when it has words.
pub fn body(model: &str, system: &str, temperature: f64, turns: &[Turn]) -> String {
   let mut messages = Vec::new();
   if !system.trim().is_empty() {
      messages.push(format!("{{\"role\":\"system\",\"content\":{}}}", quoted(system.trim())));
   }
   for turn in turns {
      let role = if turn.mine { "user" } else { "assistant" };
      messages.push(format!("{{\"role\":\"{role}\",\"content\":{}}}", quoted(&turn.text)));
   }
   format!(
      "{{\"model\":{},\"temperature\":{},\"messages\":[{}]}}",
      quoted(model.trim()),
      temperature.clamp(0.0, 2.0),
      messages.join(",")
   )
}

/// Where the chat request goes for a base like `https://api.groq.com/openai/v1`.
pub fn endpoint(base: &str) -> String {
   format!("{}/chat/completions", base.trim().trim_end_matches('/'))
}

/// `text` cut to `most` letters on a letter boundary, with a note when cut.
pub fn clip(text: &str, most: usize) -> String {
   let text = text.trim();
   if text.chars().count() <= most {
      return text.to_owned();
   }
   let cut: String = text.chars().take(most).collect();
   format!("{cut}\n(cut short; ask for less to see it all)")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_command() {
      assert_eq!(action("  "), Action::Help);
      assert_eq!(action("Reset"), Action::Reset);
      assert_eq!(action(" why is the sky blue? "), Action::Ask("why is the sky blue?".to_owned()));
   }

   #[test]
   fn keeps_the_newest_turns() {
      let mut history = History::default();
      for round in 0..4 {
         history.push(true, format!("q{round}"), 2);
         history.push(false, format!("a{round}"), 2);
      }
      let texts: Vec<_> = history.turns.iter().map(|turn| turn.text.as_str()).collect();
      assert_eq!(texts, ["q2", "a2", "q3", "a3"]);
      history.clear();
      assert!(history.turns.is_empty());
   }

   #[test]
   fn builds_the_request() {
      let turns = [Turn { mine: true, text: "say \"hi\"\nnow".to_owned() }];
      assert_eq!(
         body("m", "be brief", 0.5, &turns),
         "{\"model\":\"m\",\"temperature\":0.5,\"messages\":[{\"role\":\"system\",\"content\":\
          \"be brief\"},{\"role\":\"user\",\"content\":\"say \\\"hi\\\"\\nnow\"}]}"
      );
      assert!(!body("m", " ", 3.0, &turns).contains("system"));
      assert!(body("m", "", 3.0, &turns).contains("\"temperature\":2,"));
      assert_eq!(endpoint("https://x.test/v1/ "), "https://x.test/v1/chat/completions");
   }

   #[test]
   fn clips_long_answers() {
      assert_eq!(clip(" short ", 10), "short");
      assert!(clip(&"é".repeat(20), 10).starts_with(&"é".repeat(10)));
      assert!(clip(&"a".repeat(20), 10).ends_with("ask for less to see it all)"));
   }
}
