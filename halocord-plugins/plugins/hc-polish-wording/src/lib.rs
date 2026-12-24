//! Polish Wording: tidies the wording of the messages you send.
//!
//! Equicord's version changed the text in a before-send listener. Here the send hook does the same
//! fixes: missing apostrophes, full contractions, capital letters and full stops, with code left
//! alone.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   host::now,
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

const SEND: u32 = 0;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "quickDisable",
      title = "Pause",
      description = "Leave messages as typed without turning the plugin off",
      default = false
   )]
   paused:      bool,
   #[setting(
      key = "blockedWords",
      title = "Words never capitalised",
      description = "Sentences starting with these words keep a small first letter (comma \
                     separated)",
      default = ""
   )]
   blocked:     String,
   #[setting(
      key = "fixApostrophes",
      title = "Fix apostrophes",
      description = "Turn dont into don't, im into I'm and so on",
      default = true
   )]
   apostrophes: bool,
   #[setting(
      key = "expandContractions",
      title = "Write contractions in full",
      description = "Turn don't into do not, I'm into I am and so on",
      default = false
   )]
   expand:      bool,
   #[setting(
      key = "fixCapitalization",
      title = "Capital letters",
      description = "Start each sentence and a lone i with a capital",
      default = false
   )]
   capitals:    bool,
   #[setting(
      key = "fixPunctuation",
      title = "Full stops",
      description = "End each line with a full stop when it has none",
      default = false
   )]
   periods:     bool,
   #[setting(
      key = "fixPunctuationFrequency",
      title = "Full stop chance",
      description = "Percent of messages that get full stops",
      default = 100.0
   )]
   period_odds: f64,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct PolishWording;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Tidies the wording of messages you send: apostrophes, capitals and full stops",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for PolishWording {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(SEND)));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      if options.paused {
         return Verdict::Keep;
      }
      let fixes = logic::Fixes {
         apostrophes: options.apostrophes,
         expand:      options.expand,
         capitals:    options.capitals,
         periods:     options.periods && logic::lucky(now(), options.period_odds),
      };
      let changed = logic::polish(&text, fixes, &logic::blocked_words(&options.blocked));
      if changed == text { Verdict::Keep } else { Verdict::Replace(changed) }
   }
}
