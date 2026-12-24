mod logic;

use std::cell::RefCell;

use logic::Target;
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   entities::Message,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      navigate,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "The /jumpto command",
      description = "Jump to a message by its link or id, even one from someone you blocked",
      default = true
   )]
   command:   bool,
   #[setting(
      key = "replyRow",
      title = "Jump to the replied message",
      description = "A row on a reply that jumps to the message it answers, without unblocking anyone",
      default = true
   )]
   reply_row: bool,
}

const COMMAND: u32 = 1;
const REPLY: u32 = 2;

struct Held {
   _command: Option<Command>,
   _row:     Option<Action>,
}

thread_local! {
   static HELD: RefCell<Held> = const { RefCell::new(Held { _command: None, _row: None }) };
}

fn go(target: Target) -> Option<String> {
   navigate(target.guild, target.channel, Some(target.message))
      .err()
      .map(|err| format!("Could not jump there ({})", err.name()))
}

fn declare() -> Result<Command, String> {
   let shape = CommandShape::Options(vec![CommandOption {
      name: "message".to_owned(),
      description: "A message link, or its id in this chat".to_owned(),
      kind: OptionKind::Text,
      required: true,
      ..Default::default()
   }]);
   declare_command(COMMAND, "jumpto", "Jump to a message by link or id", None, &shape)
      .map_err(|err| format!("could not add /jumpto ({err:?})"))
}

fn row(shown: bool) -> Option<Action> {
   if !shown {
      return None;
   }
   add_message_action(REPLY, &MessageAction {
      row:         Choice {
         label:  "Jump to the replied message".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      // Only a reply has somewhere to jump to.
      conditional: true,
      children:    Vec::new(),
   })
   .inspect_err(|err| write(Level::Info, &format!("hc-no-unblock-to-jump: no message row: {}", err.name())))
   .ok()
}

fn place(options: &Options) {
   let command = if options.command {
      declare().inspect_err(|err| write(Level::Info, &format!("hc-no-unblock-to-jump: {err}"))).ok()
   } else {
      None
   };
   let row = row(options.reply_row);
   HELD.with_borrow_mut(|held| {
      held._command = command;
      held._row = row;
   });
}

/// The text of the option called `name`.
fn argument(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match &arg.value {
      OptionValue::Text(text) => Some(text.clone()),
      _ => None,
   })
}

struct NoUnblockToJump;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Jump to a message from someone you blocked without unblocking them",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for NoUnblockToJump {
   async fn init() -> Result<(), String> {
      place(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Command | OptionsKey::ReplyRow) {
         place(&options);
      }
   }

   async fn invoked(tag: u32, invocation: Invocation, place: Place) -> Outcome {
      if tag != COMMAND {
         return Outcome::None;
      }
      let Some(text) = argument(&invocation, "message") else {
         return Outcome::Reply("Give a message link or id.".to_owned());
      };
      match logic::target(&text, place.channel) {
         Some(target) => go(target).map_or(Outcome::None, Outcome::Reply),
         None => Outcome::Reply("That is not a message link or id.".to_owned()),
      }
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      tag == REPLY && message.reply_to().is_some()
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      if tag != REPLY {
         return;
      }
      let (Some(channel), Some(replied)) = (message.channel(), message.reply_to()) else {
         toast("This message is not a reply");
         return;
      };
      if let Some(problem) = go(Target { guild: message.guild(), channel, message: replied }) {
         toast(&problem);
      }
   }
}
