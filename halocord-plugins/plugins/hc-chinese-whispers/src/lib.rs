mod logic;

use std::cell::RefCell;

use logic::Dice;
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
   host::now,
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
      key = "intensity",
      title = "Languages to pass through",
      description = "How many languages the message goes through before coming home, 1 to 20",
      default = 20.0
   )]
   intensity: f64,
   #[setting(
      key = "shuffle",
      title = "Random languages",
      description = "On picks each language at random. Off walks a fixed list from a random start",
      default = true
   )]
   shuffle:   bool,
   #[setting(
      key = "home",
      title = "Final language",
      description = "The language code it ends in, like en, de or fr",
      default = "en"
   )]
   home:      String,
   #[setting(
      key = "showRoute",
      title = "Show the route",
      description = "Add the languages it went through under the result",
      default = false
   )]
   route:     bool,
   #[setting(
      key = "send",
      title = "Send the result",
      description = "On sends the garbled message to the chat as you. Off shows it only to you",
      default = false
   )]
   send:      bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

async fn hop(text: &str, to: &str) -> Option<String> {
   let request = Request {
      method: Method::Get,
      url: logic::link(text, to),
      headers: Vec::new(),
      body: None,
   };
   let reply = fetch(request).await.ok()?;
   if reply.status != 200 {
      return None;
   }
   let json = Value::parse(&String::from_utf8_lossy(&reply.body))?;
   let pieces = json.items().into_iter().next()?.items();
   let out: String = pieces.iter().filter_map(|piece| piece.items().into_iter().next()?.text()).collect();
   (!out.trim().is_empty()).then_some(out)
}

struct ChineseWhispers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds /whisper, which runs a message through several languages with Google's free translator and back, for a garbled result",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ChineseWhispers {
   async fn init() -> Result<(), String> {
      let text = Parameter {
         name:        "message".to_owned(),
         description: "The text to garble".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      };
      let command = declare(0, "whisper", "Pass a message through several languages and back", None, &[text])
         .map_err(|err| format!("/whisper: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let mut text = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            CommandValue::Text(text) => Some(text),
            _ => None,
         })
         .unwrap_or_default();
      if text.trim().is_empty() {
         return Outcome::Reply("Type a message after /whisper.".to_owned());
      }
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=20")]
      let count = options.intensity.clamp(1.0, 20.0) as usize;
      let home = if options.home.trim().is_empty() { "en" } else { options.home.trim() };
      let route = logic::route(count, options.shuffle, home, &mut Dice::new(now()));
      for language in &route {
         match hop(&text, language).await {
            Some(next) => text = next,
            None => {
               return Outcome::Reply(format!("Whisper: the translator stopped answering at {language}."));
            },
         }
      }
      if options.route {
         text.push_str(&format!("\n-# {}", route.join(" → ")));
      }
      if options.send { Outcome::Send(text) } else { Outcome::Reply(text) }
   }
}
