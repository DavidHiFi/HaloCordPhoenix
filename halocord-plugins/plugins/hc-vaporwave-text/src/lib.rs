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
   send: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct VaporwaveText;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds /vaporwave, which turns your message into wide fullwidth letters",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for VaporwaveText {
   async fn init() -> Result<(), String> {
      let about = "Convert text to fullwidth aesthetic characters";
      let command = declare(0, "vaporwave", about, None, &[Parameter {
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
      let Some(text) = arguments.into_iter().find_map(|argument| {
         match argument.value {
            Value::Text(text) if !text.trim().is_empty() => Some(text),
            _ => None,
         }
      }) else {
         return Outcome::None;
      };
      let options = Options::load();
      let out = logic::fullwidth(&text);
      if options.send { Outcome::Send(out) } else { Outcome::Reply(out) }
   }
}
