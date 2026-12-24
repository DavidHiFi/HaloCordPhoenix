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
      key = "icon",
      title = "Poll icon",
      description = "Shown before the question. Leave empty for none",
      default = "📊"
   )]
   icon:        String,
   #[setting(
      key = "maxOptions",
      title = "Most options",
      description = "Options past this many are left out, from 2 to 10",
      default = 10.0
   )]
   max_options: f64,
   #[setting(
      key = "error",
      title = "Help text",
      description = "Shown only to you when the poll has no question or too few options",
      default = "Need a question and at least two options, split with `|`."
   )]
   error:       String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct PollMaker;

#[sunbird_sdk::plugin(
   settings: Options,
   description: "/poll formats a quick poll. Use: question | option | option ...",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for PollMaker {
   async fn init() -> Result<(), String> {
      let command = declare(
         0,
         "poll",
         "Make a poll: question | option one | option two",
         None,
         &[Parameter {
            name:        "text".to_owned(),
            description: "question | option | option ...".to_owned(),
            kind:        ParameterKind::Text,
            required:    true,
         }],
      )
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
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small count")]
      let max = options.max_options.round().max(0.0) as usize;
      match logic::poll(&text, &options.icon, max) {
         Some(poll) => Outcome::Send(poll),
         None => Outcome::Reply(options.error),
      }
   }
}
