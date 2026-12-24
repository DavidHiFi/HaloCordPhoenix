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
      description = "Send the score to the channel. Off shows it only to you",
      default = true
   )]
   send: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn person(name: &str, which: &str) -> Parameter {
   Parameter {
      name:        name.to_owned(),
      description: format!("Person {which}"),
      kind:        ParameterKind::Text,
      required:    true,
   }
}

struct ShipCalc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds /ship, which rates the love between two people",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ShipCalc {
   async fn init() -> Result<(), String> {
      let parameters = [person("a", "one"), person("b", "two")];
      let about = "Calculate a love percentage between two people";
      let command =
         declare(0, "ship", about, None, &parameters).map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let text = |name: &str| {
         arguments.iter().find_map(|argument| {
            match &argument.value {
               Value::Text(text) if argument.name == name => Some(text.clone()),
               _ => None,
            }
         })
      };
      let (Some(a), Some(b)) = (text("a"), text("b")) else {
         return Outcome::None;
      };
      let line = logic::line(&a, &b);
      if Options::load().send { Outcome::Send(line) } else { Outcome::Reply(line) }
   }
}
