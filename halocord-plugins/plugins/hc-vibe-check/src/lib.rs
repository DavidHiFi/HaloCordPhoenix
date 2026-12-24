mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   host::now,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "send",
      title = "Send it",
      description = "Send the vibe to the channel. Off shows it only to you",
      default = true
   )]
   send:    bool,
   #[setting(
      key = "builtin",
      title = "Built-in vibes",
      description = "Pick from the ten vaporwave moods the plugin comes with",
      default = true
   )]
   builtin: bool,
   #[setting(
      key = "own",
      title = "Your own vibes",
      description = "More moods to pick from, one per line",
      default = "",
      multiline
   )]
   own:     String,
}

const EMPTY: &str = "No vibes to pick from. Turn on the built-in ones or add your own";

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct VibeCheck;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds /vibe, which drops a random vaporwave mood into chat",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for VibeCheck {
   async fn init() -> Result<(), String> {
      let command = declare(0, "vibe", "Send a random vaporwave vibe", None, &[])
         .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      match logic::pick(options.builtin, &options.own, now()) {
         Some(vibe) if options.send => Outcome::Send(vibe),
         Some(vibe) => Outcome::Reply(vibe),
         None => Outcome::Reply(EMPTY.to_owned()),
      }
   }
}
