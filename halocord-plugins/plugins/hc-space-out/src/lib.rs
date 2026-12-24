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
      description = "Send the result to the channel. Off shows it only to you",
      default = true
   )]
   send:      bool,
   #[setting(
      key = "separator",
      title = "Gap",
      description = "What goes between the letters",
      default = " "
   )]
   separator: String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct SpaceOut;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds /spaceout, which puts a space between every letter of your message",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SpaceOut {
   async fn init() -> Result<(), String> {
      let command = declare(0, "spaceout", "Space out every letter", None, &[Parameter {
         name:        "message".to_owned(),
         description: "The text to space out".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      }])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let Some(text) = arguments.into_iter().find_map(|argument| {
         match argument.value {
            Value::Text(text) if !text.trim().is_empty() => Some(text),
            _ => None,
         }
      }) else {
         return Outcome::None;
      };
      let options = Options::load();
      let out = logic::space_out(&text, &options.separator);
      if options.send { Outcome::Send(out) } else { Outcome::Reply(out) }
   }
}
