mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::Row;
use sunbird::plugin::{
   appearance::open_themes_folder,
   log::{
      Level,
      write,
   },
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
      choose,
      mount,
      open_sunbird_settings,
      toast,
   },
};
use sunbird_sdk::Slot;

const TITLE: &str = "HaloCord Toolbox";
/// The plugin that owns the chosen theme, so its page is where themes are picked.
const THEMES: &str = "desktop-themes";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showPluginMenu",
      title = "Plugins in the menu",
      description = "Show the plugins row in the toolbox",
      default = true
   )]
   plugins: bool,
}

thread_local! {
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn add_button() {
   let look = Component::Button(Button {
      label:    TITLE.to_owned(),
      icon:     Some(Icon::Mana("Wrench".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   let made = Node::create(0, &look)
      .and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)));
   match made {
      Ok(mounted) => BUTTON.set(Some(mounted)),
      Err(err) => write(Level::Info, &format!("hc-toolbox: no button: {}", err.name())),
   }
}

async fn menu() {
   let rows = logic::rows(Options::load().plugins);
   let options = rows
      .iter()
      .map(|row| Choice {
         label:  row.label().to_owned(),
         icon:   Some(Icon::Mana(row.icon().to_owned())),
         danger: false,
      })
      .collect();
   let Some(picked) = choose(Some(TITLE.to_owned()), None, options).await else {
      return;
   };
   let opened = match rows.get(picked as usize) {
      Some(Row::Plugins) => open_sunbird_settings(None).is_ok(),
      Some(Row::Themes) => open_sunbird_settings(Some(THEMES)).is_ok(),
      Some(Row::ThemesFolder) => open_themes_folder().is_ok(),
      None => true,
   };
   if !opened {
      toast("HaloCord Toolbox couldn't open that");
   }
}

struct Toolbox;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "A wrench in the title bar for your plugins and themes",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: true,
)]
impl Plugin for Toolbox {
   async fn init() -> Result<(), String> {
      add_button();
      Ok(())
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         menu().await;
      }
   }
}
