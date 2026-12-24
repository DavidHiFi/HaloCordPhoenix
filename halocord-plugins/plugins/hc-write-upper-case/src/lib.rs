mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler;
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "blockedWords",
      title = "Words to leave alone",
      description = "Sentences starting with one of these, comma separated, keep their first letter as typed",
      default = "http, https, ok"
   )]
   blocked_words: String,
   #[setting(
      key = "skipCode",
      title = "Leave code alone",
      description = "Never change text inside backticks",
      default = true
   )]
   skip_code:     bool,
}

thread_local! {
   static SEND: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct WriteUpperCase;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Starts every sentence you send with a capital letter",
   version: "0.1.0",
   author: "HaloCord (from Equicord's WriteUpperCase by Samwich and KrystalSkull)",
   enabled: false,
)]
impl Plugin for WriteUpperCase {
   async fn init() -> Result<(), String> {
      SEND.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> messages_handler::Verdict {
      let options = Options::load();
      let blocked = logic::blocked_words(&options.blocked_words);
      let capitalised = logic::capitalise(&text, &blocked, options.skip_code);
      if capitalised == text {
         messages_handler::Verdict::Keep
      } else {
         messages_handler::Verdict::Replace(capitalised)
      }
   }
}
