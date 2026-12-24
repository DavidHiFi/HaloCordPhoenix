mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::Rules;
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
      key = "dash",
      title = "Lines starting with -",
      description = "Keep the dash instead of a bullet",
      default = true
   )]
   dash:      bool,
   #[setting(
      key = "star",
      title = "Lines starting with *",
      description = "Keep the star instead of a bullet",
      default = true
   )]
   star:      bool,
   #[setting(
      key = "plus",
      title = "Lines starting with +",
      description = "Keep the plus instead of a bullet",
      default = true
   )]
   plus:      bool,
   #[setting(
      key = "numbered",
      title = "Numbered lines",
      description = "Keep lines like 1. as typed instead of a numbered list",
      default = false
   )]
   numbered:  bool,
   #[setting(
      key = "skipCode",
      title = "Leave code blocks alone",
      description = "Lines inside ``` blocks stay as typed",
      default = true
   )]
   skip_code: bool,
}

impl Options {
   fn rules(&self) -> Rules {
      Rules {
         dash:      self.dash,
         star:      self.star,
         plus:      self.plus,
         numbered:  self.numbered,
         skip_code: self.skip_code,
      }
   }
}

struct State {
   rules: Rules,
   _send: SendHook,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct NoBulletPoints;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Lines you start with - , * or + go out as typed instead of becoming a bulleted list",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for NoBulletPoints {
   async fn init() -> Result<(), String> {
      STATE.set(Some(State {
         rules: Options::load().rules(),
         _send: hook_send(0),
      }));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      STATE
         .with_borrow(|state| logic::rewrite(&text, &state.as_ref()?.rules))
         .map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            state.rules = options.rules();
         }
      });
   }
}
