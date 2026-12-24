mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::Keep;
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
      key = "keepTags",
      title = "Leave mentions and emoji",
      description = "Mentions, custom emoji, channel links and timestamps keep working",
      default = true
   )]
   tags:  bool,
   #[setting(
      key = "keepLinks",
      title = "Leave web links",
      description = "Links stay clickable",
      default = true
   )]
   links: bool,
   #[setting(
      key = "keepCode",
      title = "Leave code",
      description = "Text inside ` or ``` stays as typed",
      default = true
   )]
   code:  bool,
}

impl Options {
   fn keep(&self) -> Keep {
      Keep {
         tags:  self.tags,
         links: self.links,
         code:  self.code,
      }
   }
}

struct State {
   keep:  Keep,
   _send: SendHook,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct AutoVaporwave;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   enabled: false,
   description: "Every message you send goes out in ｆｕｌｌ－ｗｉｄｔｈ letters",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AutoVaporwave {
   async fn init() -> Result<(), String> {
      STATE.set(Some(State {
         keep:  Options::load().keep(),
         _send: hook_send(0),
      }));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      STATE
         .with_borrow(|state| logic::vaporwave(&text, state.as_ref()?.keep))
         .map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            state.keep = options.keep();
         }
      });
   }
}
