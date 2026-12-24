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
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "send",
      title = "Send it",
      description = "Send the 1337 text as your message. Off shows it only to you, to copy",
      default = true
   )]
   send: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct LeetText;

#[sunbird_sdk::plugin(
   settings: Options,
   description: "/leet rewrites your message in 1337 5p34k",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for LeetText {
   async fn init() -> Result<(), String> {
      let command = declare(0, "leet", "Convert to leetspeak", None, &[Parameter {
         name:        "message".to_owned(),
         description: "The text to convert".to_owned(),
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
      let out = logic::leet(&text);
      if out.is_empty() {
         Outcome::None
      } else if Options::load().send {
         Outcome::Send(out)
      } else {
         Outcome::Reply(out)
      }
   }
}
