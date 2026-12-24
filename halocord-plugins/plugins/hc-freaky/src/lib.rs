mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   host::now,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "tongueChance",
      title = "Tongue chance",
      description = "Percent of messages that end with the tongue instead of the heart",
      default = 25.0
   )]
   tongue_chance: f64,
   #[setting(key = "tongue", title = "Tongue ending", description = "The rarer ending", default = "👅")]
   tongue:        String,
   #[setting(key = "heart", title = "Heart ending", description = "The usual ending", default = "❤️")]
   heart:         String,
   #[setting(
      key = "send",
      title = "Send it",
      description = "Send the text as your message. Off shows it only to you, to copy",
      default = true
   )]
   send:          bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct Freaky;

#[sunbird_sdk::plugin(
   settings: Options,
   description: "/freakytransform writes your message in curly script letters",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Freaky {
   async fn init() -> Result<(), String> {
      let command = declare(0, "freakytransform", "it's freaky.", None, &[Parameter {
         name:        "message".to_owned(),
         description: "yoooo freaky".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      }])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let text = arguments
         .into_iter()
         .find_map(|argument| {
            match argument.value {
               Value::Text(text) => Some(text),
               _ => None,
            }
         })
         .unwrap_or_default();
      let options = Options::load();
      let out = logic::freaky(
         &text,
         now() % 100,
         options.tongue_chance,
         &options.tongue,
         &options.heart,
      );
      if options.send {
         Outcome::Send(out)
      } else {
         Outcome::Reply(out)
      }
   }
}
