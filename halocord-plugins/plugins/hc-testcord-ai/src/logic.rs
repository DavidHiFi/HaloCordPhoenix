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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
   pub mine:     bool,
   pub text:     String,
   /// Pictures that go with it, as `data:` links.
   pub pictures: Vec<String>,
}

/// The chat so far, kept to the newest `keep` questions and their answers.
#[derive(Default)]
pub struct History {
   pub turns: Vec<Turn>,
}

impl History {
   pub fn push(&mut self, mine: bool, text: String, keep: usize) {
      self.turns.push(Turn { mine, text, pictures: Vec::new() });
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

/// What one turn says: plain words, or words and pictures in parts.
fn content(turn: &Turn) -> String {
   if turn.pictures.is_empty() {
      return quoted(if turn.text.is_empty() { "(empty message)" } else { &turn.text });
   }
   let words = (!turn.text.is_empty())
      .then(|| format!("{{\"type\":\"text\",\"text\":{}}}", quoted(&turn.text)));
   let pictures = turn.pictures.iter().map(|picture| {
      format!("{{\"type\":\"image_url\",\"image_url\":{{\"url\":{}}}}}", quoted(picture))
   });
   format!("[{}]", words.into_iter().chain(pictures).collect::<Vec<_>>().join(","))
}

/// The OpenAI-style chat request for `turns`, with `system` first when it has words. `limit` is
/// the longest answer wanted, in the service's own tokens.
pub fn body(model: &str, system: &str, temperature: f64, turns: &[Turn], limit: Option<u32>) -> String {
   let mut messages = Vec::new();
   if !system.trim().is_empty() {
      messages.push(format!("{{\"role\":\"system\",\"content\":{}}}", quoted(system.trim())));
   }
   for turn in turns {
      let role = if turn.mine { "user" } else { "assistant" };
      messages.push(format!("{{\"role\":\"{role}\",\"content\":{}}}", content(turn)));
   }
   let limit = limit.map(|limit| format!("\"max_tokens\":{limit},")).unwrap_or_default();
   format!(
      "{{\"model\":{},\"temperature\":{},{limit}\"messages\":[{}]}}",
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

/// Where a service like `https://api.groq.com/openai/v1` lists its models.
pub fn models(base: &str) -> String {
   format!("{}/models", base.trim().trim_end_matches('/'))
}

/// The most of a text file that goes with a question.
const FILE_LETTERS: usize = 8000;

/// A text file the way the service is shown it.
pub fn file_part(name: &str, text: &str) -> String {
   let cut: String = text.chars().take(FILE_LETTERS).collect();
   format!("--- File: {name} ---\n{cut}")
}

/// One message in the chat window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
   pub mine:     bool,
   pub text:     String,
   pub at_ms:    u64,
   /// An answer that failed: shown, but never sent along or saved.
   pub failed:   bool,
   /// The names of the files that went with it.
   pub files:    Vec<String>,
   /// What its text files said.
   pub parts:    Vec<String>,
   /// Its pictures, kept only until Discord closes.
   pub pictures: Vec<String>,
}

impl Line {
   pub fn turn(&self) -> Turn {
      let mut words = self.parts.clone();
      if !self.text.is_empty() {
         words.push(self.text.clone());
      }
      Turn { mine: self.mine, text: words.join("\n\n"), pictures: self.pictures.clone() }
   }
}

/// Whether a message carries on from the one above, so its name isn't said again.
pub fn grouped(before: Option<&Line>, line: &Line) -> bool {
   before.is_some_and(|before| {
      before.mine == line.mine && line.at_ms.saturating_sub(before.at_ms) < 90_000
   })
}

/// A time like 9:29 pm, `offset` seconds from UTC.
pub fn clock(at_ms: u64, offset: i32) -> String {
   let seconds = i64::try_from(at_ms / 1000).unwrap_or(0) + i64::from(offset);
   let minutes = seconds.div_euclid(60).rem_euclid(24 * 60);
   let (hour, minute) = (minutes / 60, minutes % 60);
   let half = if hour < 12 { "am" } else { "pm" };
   format!("{}:{minute:02} {half}", if hour % 12 == 0 { 12 } else { hour % 12 })
}

/// A stretch of an answer: code as it was written, or words.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
   Code(String),
   Words(String),
}

/// An answer cut where its code blocks start and end. A block that never ends is still code.
pub fn pieces(text: &str) -> Vec<Piece> {
   fn close(lines: &mut Vec<&str>, code: bool, out: &mut Vec<Piece>) {
      let text = lines.join("\n");
      lines.clear();
      if text.trim().is_empty() {
         return;
      }
      out.push(if code { Piece::Code(text) } else { Piece::Words(plain(text.trim())) });
   }
   let (mut out, mut lines, mut code) = (Vec::new(), Vec::new(), false);
   for line in text.lines() {
      if line.trim_start().starts_with("```") {
         close(&mut lines, code, &mut out);
         code = !code;
      } else {
         lines.push(line);
      }
   }
   close(&mut lines, code, &mut out);
   out
}

/// Words without the marks for bold and code, which a window would show as they are.
fn plain(text: &str) -> String {
   text.replace("**", "").replace('`', "")
}

/// Something the AI was asked to do in Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
   Message { to: String, text: String },
   Call { to: String },
   Join { channel: String },
}

impl Task {
   /// The task in the service's answer, or none when it was only a question.
   pub fn new(kind: &str, target: &str, text: &str) -> Option<Self> {
      let target = target.trim().to_owned();
      if target.is_empty() {
         return None;
      }
      match kind {
         "send_dm" => {
            let text = if text.trim().is_empty() { "Hello!" } else { text.trim() };
            Some(Self::Message { to: target, text: text.to_owned() })
         },
         "call" => Some(Self::Call { to: target }),
         "join_voice" => Some(Self::Join { channel: target }),
         _ => None,
      }
   }
}

/// Whether a question might be a job to do in Discord, so it is worth asking the service.
pub fn may_be_task(text: &str) -> bool {
   const SIGNS: [&str; 20] = [
      "envoie", "envoyer", "env ", "msg", "message to", "message a ", "tell ", "dis a ", "dm",
      "appel", "call", "rejoins", "rejoindre", "rej ", "voc", "vocal", "connecte", "salon", "voice",
      "message ",
   ];
   let text = text.to_lowercase();
   SIGNS.iter().any(|sign| text.contains(sign))
}

/// What the service is told so it answers with a task and nothing else.
pub fn task_prompt(friends: &str) -> String {
   format!(
      "You are a Discord command parser. You read an instruction and return ONLY valid JSON.\n\n\
       Friends available: {}\n\nJSON to return based on action:\n\
       {{\"type\":\"send_dm\",\"target\":\"friend_name\",\"message\":\"exact text to send\"}}\n\
       {{\"type\":\"call\",\"target\":\"friend_name\"}}\n\
       {{\"type\":\"join_voice\",\"target\":\"voice_channel_name_only\"}}\n\
       {{\"type\":\"none\"}}\n\nRules:\n\
       1. send_dm: target is the friend's name, message is the text to send. Write it if it isn't given.\n\
       2. join_voice: target is the channel name only, not the server. \"join 222 on shibuya\" has the \
       target \"222\".\n\
       3. Return {{\"type\":\"none\"}} only if it's clearly not a Discord action.\n\
       4. Do NOT put ANY text before or after the JSON.",
      if friends.is_empty() { "none" } else { friends }
   )
}

/// The JSON in an answer that may have been wrapped in a code block.
pub fn bare_json(answer: &str) -> &str {
   match (answer.find('{'), answer.rfind('}')) {
      (Some(start), Some(end)) if start < end => &answer[start..=end],
      _ => "",
   }
}

/// Someone on the friends list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
   pub id:       u64,
   pub username: String,
   pub display:  Option<String>,
}

impl Friend {
   pub fn name(&self) -> &str {
      self.display.as_deref().unwrap_or(&self.username)
   }
}

/// The friend called `name`. A whole name wins over part of one.
pub fn find_friend<'a>(friends: &'a [Friend], name: &str) -> Option<&'a Friend> {
   let name = name.trim().to_lowercase();
   if name.is_empty() {
      return None;
   }
   let names = |friend: &Friend| [friend.name().to_lowercase(), friend.username.to_lowercase()];
   friends
      .iter()
      .find(|friend| names(friend).contains(&name))
      .or_else(|| friends.iter().find(|friend| names(friend).iter().any(|one| one.contains(&name))))
}

/// Whether voice channel `channel` is the one asked for: "222 on shibuya" asks for "222".
pub fn is_channel(channel: &str, asked: &str) -> bool {
   let (channel, asked) = (channel.to_lowercase(), asked.trim().to_lowercase());
   let words: Vec<&str> = asked
      .split_whitespace()
      .enumerate()
      .take_while(|(at, word)| {
         *at == 0 || !["sur", "in", "on", "dans", "du", "de", "le", "la", "les"].contains(word)
      })
      .map(|(_, word)| word)
      .collect();
   !words.is_empty() && (channel.contains(&asked) || words.iter().all(|word| channel.contains(word)))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn line(mine: bool, at_ms: u64) -> Line {
      Line { mine, at_ms, ..Line::default() }
   }

   #[test]
   fn sends_pictures_and_files_along() {
      let asked = Line {
         mine: true,
         text: "what is this".to_owned(),
         parts: vec![file_part("a.txt", "hello")],
         pictures: vec!["data:x".to_owned()],
         ..Line::default()
      };
      let sent = body("m", "", 1.0, &[asked.turn()], Some(1000));
      assert_eq!(
         sent,
         "{\"model\":\"m\",\"temperature\":1,\"max_tokens\":1000,\"messages\":[{\"role\":\"user\",\
          \"content\":[{\"type\":\"text\",\"text\":\"--- File: a.txt ---\\nhello\\n\\nwhat is this\"},\
          {\"type\":\"image_url\",\"image_url\":{\"url\":\"data:x\"}}]}]}"
      );
      assert!(body("m", "", 1.0, &[line(true, 0).turn()], None).contains("(empty message)"));
   }

   #[test]
   fn names_a_run_of_messages_once() {
      let first = line(true, 1_000);
      assert!(!grouped(None, &first));
      assert!(grouped(Some(&first), &line(true, 90_999)));
      assert!(!grouped(Some(&first), &line(true, 91_000)));
      assert!(!grouped(Some(&first), &line(false, 2_000)));
   }

   #[test]
   fn tells_the_time() {
      assert_eq!(clock(0, 0), "12:00 am");
      assert_eq!(clock(0, 8 * 3600), "8:00 am");
      assert_eq!(clock(12 * 3_600_000 + 5 * 60_000, 0), "12:05 pm");
      assert_eq!(clock(0, -3600), "11:00 pm");
   }

   #[test]
   fn takes_code_out_of_an_answer() {
      let found = pieces("**Try** `this`:\n```rust\nlet a = 1;\n```\nDone");
      assert_eq!(found, [
         Piece::Words("Try this:".to_owned()),
         Piece::Code("let a = 1;".to_owned()),
         Piece::Words("Done".to_owned()),
      ]);
      assert_eq!(pieces("```\nopen"), [Piece::Code("open".to_owned())]);
      assert!(pieces(" \n").is_empty());
   }

   #[test]
   fn reads_tasks() {
      assert!(may_be_task("Message Sam hello"));
      assert!(!may_be_task("why is the sky blue"));
      assert_eq!(bare_json("```json\n{\"type\":\"none\"}\n```"), "{\"type\":\"none\"}");
      assert_eq!(bare_json("} no {"), "");
      assert_eq!(Task::new("none", "x", ""), None);
      assert_eq!(Task::new("call", " ", ""), None);
      let hello = Task::Message { to: "Sam".to_owned(), text: "Hello!".to_owned() };
      assert_eq!(Task::new("send_dm", "Sam", " "), Some(hello));
      assert!(task_prompt("").contains("Friends available: none"));
   }

   #[test]
   fn finds_friends_and_channels() {
      let friend = |id, username: &str, display: Option<&str>| Friend {
         id,
         username: username.to_owned(),
         display: display.map(str::to_owned),
      };
      let friends = [friend(1, "samuel", None), friend(2, "x", Some("Sam"))];
      assert_eq!(find_friend(&friends, "sam").map(|one| one.id), Some(2));
      assert_eq!(find_friend(&friends, "muel").map(|one| one.id), Some(1));
      assert_eq!(find_friend(&friends, " "), None);
      assert!(is_channel("222 lounge", "222 on shibuya"));
      assert!(is_channel("Gaming Room", "room gaming"));
      assert!(!is_channel("General", "222"));
      assert!(!is_channel("General", " "));
   }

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
      let turns = [Turn { mine: true, text: "say \"hi\"\nnow".to_owned(), ..Turn::default() }];
      assert_eq!(
         body("m", "be brief", 0.5, &turns, None),
         "{\"model\":\"m\",\"temperature\":0.5,\"messages\":[{\"role\":\"system\",\"content\":\
          \"be brief\"},{\"role\":\"user\",\"content\":\"say \\\"hi\\\"\\nnow\"}]}"
      );
      assert!(!body("m", " ", 3.0, &turns, None).contains("system"));
      assert!(body("m", "", 3.0, &turns, None).contains("\"temperature\":2,"));
      assert_eq!(endpoint("https://x.test/v1/ "), "https://x.test/v1/chat/completions");
   }

   #[test]
   fn clips_long_answers() {
      assert_eq!(clip(" short ", 10), "short");
      assert!(clip(&"é".repeat(20), 10).starts_with(&"é".repeat(10)));
      assert!(clip(&"a".repeat(20), 10).ends_with("ask for less to see it all)"));
   }
}
