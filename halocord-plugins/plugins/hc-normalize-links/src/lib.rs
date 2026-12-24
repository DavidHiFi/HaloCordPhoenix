mod logic;

use std::{
   borrow::Cow,
   cell::RefCell,
};

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   entities::Message,
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onlyMessages",
      title = "Only message links",
      description = "Change only links to messages and channels. Off changes every Canary and PTB link",
      default = true
   )]
   only_messages: bool,
   #[setting(
      key = "oldDomain",
      title = "Fix discordapp.com",
      description = "Also turn old discordapp.com links into discord.com",
      default = true
   )]
   old_domain:    bool,
}

thread_local! {
   static COPY_ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct NormalizeLinks;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Copies stable Discord message links and normalizes Canary and PTB links you send",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for NormalizeLinks {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Copy Normalized Message Link".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let action = add_message_action(0, &row)
         .map_err(|err| format!("message action: {}", err.name()))?;
      COPY_ROW.set(Some(action));
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message.id().is_some() && message.channel().is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      if let (Some(channel), Some(id)) = (message.channel(), message.id()) {
         copy(&logic::message_link(message.guild(), channel, id));
      }
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      if !text.contains("://") {
         return Verdict::Keep;
      }
      let options = Options::load();
      match logic::normalize(&text, logic::Rules {
         only_messages: options.only_messages,
         old_domain:    options.old_domain,
      }) {
         Cow::Borrowed(_) => Verdict::Keep,
         Cow::Owned(fixed) => Verdict::Replace(fixed),
      }
   }
}
