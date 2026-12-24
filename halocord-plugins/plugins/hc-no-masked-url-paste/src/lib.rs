mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   messages::{
      ComposerHook,
      hook_pastes,
   },
   types::Place,
   ui::composer,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onlyOverSelection",
      title = "Only over selected text",
      description = "Off, every pasted link goes in as typed text, not just one pasted over a selection",
      default = true
   )]
   only_over_selection: bool,
   #[setting(
      key = "trim",
      title = "Trim spaces",
      description = "Spaces and line breaks copied around the link are left out",
      default = true
   )]
   trim:                bool,
}

thread_local! {
   static HOOK: RefCell<Option<ComposerHook>> = const { RefCell::new(None) };
}

struct NoMaskedUrlPaste;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   description: "Pasting a link over selected text puts in the plain link instead of turning the text into a hidden link",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for NoMaskedUrlPaste {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_pastes(0)));
      Ok(())
   }

   fn pasted(_tag: u32, text: String, _place: Place) -> Option<String> {
      let options = Options::load();
      let link = logic::link(&text, options.trim)?;
      if options.only_over_selection
         && !composer().is_some_and(|shown| shown.start != shown.end)
      {
         return None;
      }
      Some(link.to_owned())
   }
}
