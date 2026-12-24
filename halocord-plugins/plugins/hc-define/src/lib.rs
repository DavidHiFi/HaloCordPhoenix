mod logic;

use std::cell::RefCell;

use logic::Meaning;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "senses",
      title = "Most meanings shown",
      description = "How many meanings to list, 1 to 10",
      default = 3.0
   )]
   senses: f64,
   #[setting(
      key = "send",
      title = "Send the answer",
      description = "On sends the definition to the chat. Off shows it only to you",
      default = false
   )]
   send:   bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|found| found.text())
}

fn meanings(entry: &Value) -> Vec<Meaning> {
   let Some(list) = entry.get("meanings") else { return Vec::new() };
   list
      .items()
      .iter()
      .filter_map(|meaning| {
         let first = meaning.get("definitions")?.items().into_iter().next()?;
         Some(Meaning {
            kind:    text(meaning, "partOfSpeech").unwrap_or_default(),
            meaning: text(&first, "definition")?,
            example: text(&first, "example"),
         })
      })
      .collect()
}

async fn define(word: &str, most: usize) -> String {
   let Some(url) = logic::lookup(word) else { return "Type a word to look up".to_owned() };
   let request = Request {
      method: Method::Get,
      url,
      headers: Vec::new(),
      body: None,
   };
   let Ok(reply) = fetch(request).await else {
      return "Couldn't reach the dictionary right now.".to_owned();
   };
   let entry = (reply.status == 200)
      .then(|| Value::parse(&String::from_utf8_lossy(&reply.body)))
      .flatten()
      .and_then(|json| json.items().into_iter().next());
   let Some(entry) = entry else { return logic::answer(word, None, &[], most) };
   logic::answer(word, text(&entry, "phonetic").as_deref(), &meanings(&entry), most)
}

struct Define;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds /define, which looks a word up in the free dictionary at dictionaryapi.dev",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for Define {
   async fn init() -> Result<(), String> {
      let word = Parameter {
         name:        "word".to_owned(),
         description: "The word to look up".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      };
      let command = declare(0, "define", "Look up what a word means", None, &[word])
         .map_err(|err| format!("/define: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let word = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            CommandValue::Text(text) => Some(text),
            _ => None,
         })
         .unwrap_or_default();
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=10")]
      let most = options.senses.clamp(1.0, 10.0) as usize;
      let answer = define(&word, most).await;
      if options.send { Outcome::Send(answer) } else { Outcome::Reply(answer) }
   }
}
