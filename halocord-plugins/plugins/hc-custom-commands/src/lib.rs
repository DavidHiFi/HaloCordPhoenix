mod logic;

use std::cell::RefCell;

use logic::Tag as Saved;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as Given,
      declare,
      register,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "tagsList",
      title = "Your commands",
      description = "One per line as name: message. Write {{blank}} for something to fill in, {{blank=default}} to make it optional, and \\n for a new line. Lines starting with # are skipped",
      default = "",
      multiline
   )]
   tags:      String,
   #[setting(
      key = "listCommand",
      title = "List command",
      description = "The command that shows every custom command you have",
      default = "tags"
   )]
   list:      String,
   #[setting(
      key = "ephemeralDefault",
      title = "Only visible to you by default",
      description = "What the ephemeral option means when it is left out. The original sends to the channel",
      default = false
   )]
   ephemeral: bool,
}

/// `/tags`; each custom command takes the tag after it, in the order it is written.
const LIST: u32 = 0;
const FIRST: u32 = 1;

#[derive(Default)]
struct State {
   tags:     Vec<Saved>,
   commands: Vec<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn place_commands(options: &Options) {
   STATE.with_borrow_mut(|state| state.commands.clear());
   let tags = logic::parse_tags(&options.tags);
   let mut commands = Vec::with_capacity(tags.len() + 1);
   let list = Some(logic::clean_name(&options.list)).filter(|name| !name.is_empty()).unwrap_or_else(|| "tags".to_owned());
   match register(LIST, &list, "List all your custom commands", None) {
      Ok(command) => commands.push(command),
      Err(err) => toast(&format!("Custom Commands: /{list} is unavailable ({err:?})")),
   }
   for (index, tag) in (FIRST..).zip(tags.iter()) {
      let mut blanks = logic::blanks(&tag.message);
      blanks.sort_by_key(|blank| blank.default.is_some());
      let mut parameters: Vec<Parameter> = blanks
         .into_iter()
         .map(|blank| Parameter {
            description: blank.name.clone(),
            required:    blank.default.is_none(),
            name:        blank.name,
            kind:        ParameterKind::Text,
         })
         .collect();
      parameters.push(Parameter {
         name:        "ephemeral".to_owned(),
         description: "Whether the response should only be visible to you".to_owned(),
         kind:        ParameterKind::Boolean,
         required:    false,
      });
      match declare(index, &tag.name, &tag.name, None, &parameters) {
         Ok(command) => commands.push(command),
         Err(err) => toast(&format!("Custom Commands: /{} is unavailable ({err:?})", tag.name)),
      }
   }
   STATE.with_borrow_mut(|state| {
      state.tags = tags;
      state.commands = commands;
   });
}

fn text_of(value: &Given) -> Option<String> {
   match value {
      Given::Text(text) => Some(text.clone()),
      Given::Integer(number) => Some(number.to_string()),
      Given::Number(number) => Some(number.to_string()),
      Given::Boolean(flag) => Some(flag.to_string()),
      Given::User(id) => Some(format!("<@{id}>")),
      Given::Channel(id) => Some(format!("<#{id}>")),
      Given::Role(id) => Some(format!("<@&{id}>")),
   }
}

fn run(tag: u32, given: &dyn Fn(&str) -> Option<String>, ephemeral: Option<bool>) -> Outcome {
   if tag == LIST {
      return Outcome::Reply(STATE.with_borrow(|state| logic::listing(&state.tags)));
   }
   let Some(message) = STATE.with_borrow(|state| state.tags.get((tag - FIRST) as usize).map(|tag| tag.message.clone())) else {
      return Outcome::None;
   };
   let text = logic::fill(&message, given);
   if ephemeral.unwrap_or_else(|| Options::load().ephemeral) { Outcome::Reply(text) } else { Outcome::Send(text) }
}

struct CustomCommands;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Make your own slash commands that send a saved message, with blanks to fill in",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Running one of your commands sends its message as you",
)]
impl Plugin for CustomCommands {
   async fn init() -> Result<(), String> {
      place_commands(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key != OptionsKey::Ephemeral {
         place_commands(&settings);
      }
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let ephemeral = arguments.iter().find(|argument| argument.name == "ephemeral").and_then(|argument| match argument.value {
         Given::Boolean(flag) => Some(flag),
         _ => None,
      });
      let given = |name: &str| arguments.iter().find(|argument| argument.name == name).and_then(|argument| text_of(&argument.value));
      run(tag, &given, ephemeral)
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      run(tag, &|_| None, None)
   }
}
