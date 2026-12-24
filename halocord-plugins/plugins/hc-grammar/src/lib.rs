mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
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
      title = "Blocked words",
      description = "Words that will not be capitalised, split with commas",
      default = ""
   )]
   blocked_words: String,
   #[setting(
      key = "capitalise",
      title = "Capitalise sentences",
      description = "Start each sentence with a capital letter",
      default = true
   )]
   capitalise:    bool,
   #[setting(
      key = "apostrophes",
      title = "Fix contractions",
      description = "Put the apostrophe back in words like dont and youre",
      default = true
   )]
   apostrophes:   bool,
   #[setting(
      key = "skipWords",
      title = "Leave these words",
      description = "Real words that look like contractions, such as its or shed, split with commas",
      default = ""
   )]
   skip_words:    String,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct Grammar;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Tweaks your messages to make them look nicer and have better grammar",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Grammar {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      let mut out = text.clone();
      if options.capitalise {
         out = logic::capitalise(&out, &logic::word_list(&options.blocked_words));
      }
      if options.apostrophes {
         out = logic::contractions(&out, &logic::word_list(&options.skip_words));
      }
      if out == text { Verdict::Keep } else { Verdict::Replace(out) }
   }
}
