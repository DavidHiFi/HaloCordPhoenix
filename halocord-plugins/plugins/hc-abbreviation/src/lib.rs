mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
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
      title = "Expand abbreviations",
      description = "Whether expanding starts on. The shortcut below pauses it until you restart",
      default = true
   )]
   enabled:        bool,
   #[setting(
      key = "abbreviations",
      title = "Abbreviations",
      description = "Pairs written short=long, one per line or split by |",
      default = logic::DEFAULTS,
      multiline
   )]
   list:           String,
   #[setting(
      key = "customAbbreviations",
      title = "Your own abbreviations",
      description = "Same format. These win over the list above",
      default = "",
      multiline
   )]
   custom:         String,
   #[setting(
      key = "caseSensitive",
      title = "Match case",
      description = "Only expand a word typed with the same capitals as in the list",
      default = false
   )]
   case_sensitive: bool,
   #[setting(
      key = "showNotifications",
      title = "Say when words were expanded",
      description = "A short note after sending a message that had abbreviations",
      default = false
   )]
   notify:         bool,
   #[setting(
      key = "toggleKeybind",
      title = "On and off shortcut",
      description = "Keys that pause or resume expanding, like Ctrl+Shift+A. Ctrl or Alt is \
                     needed. Leave empty for none",
      default = "Ctrl+Shift+A"
   )]
   shortcut:       String,
   #[setting(
      key = "showToggleNotification",
      title = "Say when the shortcut is used",
      description = "A short note saying expanding is now on or off",
      default = true
   )]
   toggle_note:    bool,
   #[setting(
      key = "debugMode",
      title = "Debug mode",
      description = "Write each expansion to Sunbird's log",
      default = false
   )]
   debug:          bool,
}

struct State {
   table:     HashMap<String, String>,
   active:    bool,
   _send:     SendHook,
   _shortcut: Option<Mounted>,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn table(options: &Options) -> HashMap<String, String> {
   logic::table(&[&options.list, &options.custom], options.case_sensitive)
}

fn shortcut(options: &Options) -> Option<Mounted> {
   let keys = logic::shortcut(&options.shortcut)?;
   add_shortcut(0, &Shortcut {
      key:   keys.key,
      ctrl:  keys.ctrl,
      shift: keys.shift,
      alt:   keys.alt,
   })
   .inspect_err(|err| write(Level::Info, &format!("hc-abbreviation: no shortcut: {}", err.name())))
   .ok()
}

struct Abbreviation;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   enabled: false,
   description: "Writes out short forms like brb and idk in full when you send a message",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for Abbreviation {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let table = table(&options);
      if options.notify {
         let keys = options.shortcut.trim();
         let hint = if keys.is_empty() { String::new() } else { format!(" Toggle: {keys}") };
         toast(&format!("{} abbreviations available.{hint}", table.len()));
      }
      STATE.set(Some(State {
         table,
         active:    options.enabled,
         _send:     hook_send(0),
         _shortcut: shortcut(&options),
      }));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      let expanded = STATE.with_borrow(|state| {
         let state = state.as_ref().filter(|state| state.active)?;
         logic::expand(&text, &state.table, options.case_sensitive)
      });
      let Some((text, changed)) = expanded else { return Verdict::Keep };
      if options.notify {
         toast(&format!("Expansions: {}", logic::pairs(&changed)));
      }
      if options.debug {
         write(Level::Info, &format!("hc-abbreviation: expanded {}", logic::pairs(&changed)));
      }
      Verdict::Replace(text)
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if !matches!(event, Event::Press) {
         return;
      }
      let active = STATE.with_borrow_mut(|state| {
         let state = state.as_mut()?;
         state.active = !state.active;
         Some(state.active)
      });
      if let Some(active) = active
         && Options::load().toggle_note
      {
         toast(if active { "Abbreviations will be expanded" } else { "Abbreviations will no longer be expanded" });
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         let Some(state) = state else { return };
         state.table = table(&options);
         if matches!(key, OptionsKey::Enabled) {
            state.active = options.enabled;
         }
         if matches!(key, OptionsKey::Shortcut) {
            state._shortcut = None;
            state._shortcut = shortcut(&options);
         }
      });
   }
}
