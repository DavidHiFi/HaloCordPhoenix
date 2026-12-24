mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   appearance::restart,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Choice,
      Component,
      Mounted,
      Node,
      Shortcut,
      add_shortcut,
      choose,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "button",
      title = "Button in the title bar",
      description = "Show the restart button at the top right, beside the window buttons",
      default = true
   )]
   button:   bool,
   #[setting(
      key = "icon",
      title = "Button icon",
      description = "The name of the Discord icon to draw, such as Refresh",
      default = "Refresh"
   )]
   icon:     String,
   #[setting(
      key = "confirm",
      title = "Ask first",
      description = "Ask before restarting, so a stray click does not close Discord",
      default = true
   )]
   confirm:  bool,
   #[setting(
      key = "shortcut",
      title = "Shortcut",
      description = "Restart with Ctrl+Shift and this letter or digit. Leave empty for none",
      default = ""
   )]
   shortcut: String,
}

thread_local! {
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static SHORTCUT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn look(icon: &str) -> Component {
   Component::Button(Button {
      label:    "Restart Discord".to_owned(),
      icon:     Some(Icon::Mana(logic::icon_name(icon))),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   })
}

fn sync_button(options: &Options) {
   BUTTON.set(None);
   if !options.button {
      return;
   }
   let mounted = Node::create(0, &look(&options.icon))
      .and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)));
   match mounted {
      Ok(mounted) => BUTTON.set(Some(mounted)),
      Err(err) => toast(&format!("Restart Button could not add its button: {}", err.name())),
   }
}

fn sync_shortcut(text: &str) {
   SHORTCUT.set(None);
   let Some(key) = logic::shortcut_key(text) else {
      return;
   };
   let shortcut = Shortcut { key, ctrl: true, shift: true, alt: false };
   match add_shortcut(0, &shortcut) {
      Ok(held) => SHORTCUT.set(Some(held)),
      Err(err) => toast(&format!("Restart Button could not add its shortcut: {}", err.name())),
   }
}

async fn ask_and_restart() {
   if Options::load().confirm {
      let options = vec![
         Choice { label: "Restart".to_owned(), icon: None, danger: true },
         Choice { label: "Cancel".to_owned(), icon: None, danger: false },
      ];
      let title = Some("Restart Discord?".to_owned());
      let message = Some("Discord will close and open again.".to_owned());
      let picked = choose(title, message, options).await;
      if picked != Some(0) {
         return;
      }
   }
   if let Err(err) = restart() {
      toast(&format!("Could not restart: {err:?}"));
   }
}

struct RestartButton;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds a button at the top right that restarts Discord",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: true,
)]
impl Plugin for RestartButton {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      sync_button(&options);
      sync_shortcut(&options.shortcut);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Button | OptionsKey::Icon => sync_button(&options),
         OptionsKey::Shortcut => sync_shortcut(&options.shortcut),
         OptionsKey::Confirm => {},
      }
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         ask_and_restart().await;
      }
   }
}
