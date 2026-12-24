mod logic;

use std::cell::RefCell;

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
   log::{
      Level,
      write,
   },
   types::Place,
};

const ANNOIL: u32 = 0;
const CLAP: u32 = 1;
const BOLD: u32 = 2;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "annoil",
      title = "/annoil",
      description = "Puts every letter in its own spoiler",
      default = true
   )]
   annoil:  bool,
   #[setting(
      key = "clap",
      title = "/clap",
      description = "Puts a clap between every word",
      default = true
   )]
   clap:    bool,
   #[setting(
      key = "clapEmoji",
      title = "What goes between words",
      description = "The emoji or text /clap puts between words",
      default = "👏"
   )]
   between: String,
   #[setting(
      key = "bold",
      title = "/bold",
      description = "Writes the text in bold Unicode letters that stay bold anywhere you paste them",
      default = true
   )]
   bold:    bool,
   #[setting(
      key = "send",
      title = "Send the result",
      description = "On sends the changed text to the chat. Off shows it only to you to copy",
      default = true
   )]
   send:    bool,
}

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn add(tag: u32, name: &str, about: &str) -> Option<Command> {
   let text = Parameter {
      name:        "message".to_owned(),
      description: "The text to change".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   declare(tag, name, about, None, &[text])
      .inspect_err(|err| write(Level::Warn, &format!("hc-text-commands: /{name}: {err:?}")))
      .ok()
}

fn sync(options: &Options) {
   COMMANDS.with_borrow_mut(|held| {
      held.clear();
      let wanted = [
         (options.annoil, ANNOIL, "annoil", "Put every letter in its own spoiler"),
         (options.clap, CLAP, "clap", "Put a clap between every word"),
         (options.bold, BOLD, "bold", "Write the text in bold Unicode letters"),
      ];
      held.extend(wanted.into_iter().filter(|(on, ..)| *on).filter_map(|(_, tag, name, about)| {
         add(tag, name, about)
      }));
   });
}

struct TextCommands;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   warning: "Each command sends a message as you when Send the result is on",
   description: "Adds /annoil, /clap and /bold, which change your text before it goes out",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for TextCommands {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync(&options);
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let text = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            CommandValue::Text(text) => Some(text),
            _ => None,
         })
         .unwrap_or_default();
      let changed = match tag {
         ANNOIL => logic::annoil(&text),
         CLAP => logic::clap(&text, &options.between),
         BOLD => logic::bold(&text),
         _ => return Outcome::None,
      };
      if let Some(problem) = logic::problem(&changed) {
         return Outcome::Reply(problem);
      }
      if options.send { Outcome::Send(changed) } else { Outcome::Reply(changed) }
   }
}
