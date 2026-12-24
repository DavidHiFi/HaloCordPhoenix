mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   storage,
   types::Place,
   ui::{
      Mounted,
      Shortcut,
      add_shortcut,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Filter messages",
      description = "Filter outgoing messages. The shortcut below turns it off and on for now",
      default = true
   )]
   is_enabled:    bool,
   #[setting(
      key = "words",
      title = "Words",
      description = "Words to filter, split with commas or new lines. Whole words only, any case",
      default = ""
   )]
   words:         String,
   #[setting(
      key = "duckOnEmpty",
      title = "Duck when empty",
      description = "Send the duck when filtering empties a message. Off sends nothing",
      default = true
   )]
   duck_on_empty: bool,
   #[setting(
      key = "duck",
      title = "Duck text",
      description = "What is sent in place of an emptied message",
      default = ":duck:"
   )]
   duck:          String,
   #[setting(
      key = "shortcut",
      title = "Toggle shortcut",
      description = "Keys that turn the filter off and on, with Ctrl or Alt. Empty for none",
      default = "ctrl+alt+p"
   )]
   shortcut:      String,
   #[setting(
      key = "toasts",
      title = "Show toasts",
      description = "Say when a message was filtered",
      default = true
   )]
   toasts:        bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Toggle,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static SHORTCUT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

/// Set by the shortcut and kept across restarts, on top of the setting.
const PAUSED: &str = "paused";

fn paused() -> bool {
   storage::get(PAUSED).is_some_and(|json| json == "true")
}

fn bind(text: &str) {
   SHORTCUT.take();
   let Some((key, ctrl, shift, alt)) = logic::shortcut(text) else {
      return;
   };
   match add_shortcut(Hook::Toggle.into(), &Shortcut { key, ctrl, shift, alt }) {
      Ok(mounted) => SHORTCUT.set(Some(mounted)),
      Err(err) => toast(&format!("Profanity filter: shortcut {}", err.name())),
   }
}

struct ProfanityFilter;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Removes words you choose from your outgoing messages, whole words only",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ProfanityFilter {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      bind(&Options::load().shortcut);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Shortcut => bind(&settings.shortcut),
         OptionsKey::IsEnabled => {
            storage::delete(PAUSED);
         },
         _ => {},
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if matches!((tag, event), (Hook::Toggle, Event::Press)) {
         let now_paused = !paused();
         let _ = storage::set(PAUSED, if now_paused { "true" } else { "false" });
         let on = Options::load().is_enabled && !now_paused;
         toast(&format!("Profanity filter: {}", if on { "ON" } else { "OFF" }));
      }
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      if !options.is_enabled || paused() {
         return Verdict::Keep;
      }
      let outcome = logic::outcome(
         &text,
         &logic::words(&options.words),
         options.duck_on_empty,
         &options.duck,
      );
      if options.toasts && outcome != logic::Outcome::Keep {
         toast("Filtered profanity from message");
      }
      match outcome {
         logic::Outcome::Keep => Verdict::Keep,
         logic::Outcome::Replace(text) => Verdict::Replace(text),
         logic::Outcome::Drop => Verdict::Drop,
      }
   }
}
