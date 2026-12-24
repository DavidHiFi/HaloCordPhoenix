//! Fast Ping (TestCord's FastPing): select a user id you typed in the message box and a "Ping"
//! button turns it into a mention. Discord's desktop app gives plugins no button beside the
//! selection, so it sits with the message box's own buttons while the id stays selected.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   messages::{
      ComposerHook,
      hook_composer_changes,
   },
   types::{
      ComposerText,
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      insert_composer,
      mount,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "trailingSpace",
      title = "Trailing space",
      description = "Add a space after the mention once inserted",
      default = true
   )]
   trailing_space: bool,
}

#[derive(Default)]
struct State {
   _hook: Option<ComposerHook>,
   /// The id under the button, with the button.
   shown: Option<(String, Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn button(id: &str) -> Component {
   Component::Button(Button {
      label:    format!("Ping {id}"),
      icon:     Some(Icon::Mana("Bell".to_owned())),
      style:    ButtonStyle::Pill,
      active:   false,
      disabled: false,
   })
}

fn show(id: Option<&str>) {
   STATE.with_borrow_mut(|state| {
      let Some(id) = id else {
         state.shown = None;
         return;
      };
      if let Some((shown, node, _)) = &mut state.shown {
         if shown != id {
            let _ = node.update(&button(id));
            id.clone_into(shown);
         }
         return;
      }
      let made = Node::create(0, &button(id)).and_then(|node| {
         let mounted = mount(Slot::ComposerActions.name(), &node)?;
         Ok((node, mounted))
      });
      match made {
         Ok((node, mounted)) => state.shown = Some((id.to_owned(), node, mounted)),
         Err(err) => write(Level::Info, &format!("hc-fast-ping: no button: {}", err.name())),
      }
   });
}

struct FastPing;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   enabled: false,
   description: "Double-click a user ID you just typed in the chat box to instantly turn it into a <@mention>.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's FastPing)",
)]
impl Plugin for FastPing {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._hook = Some(hook_composer_changes(0)));
      Ok(())
   }

   async fn composer_changed(_tag: u32, composer: ComposerText, _place: Place) {
      show(logic::picked_id(&composer.text, composer.start, composer.end));
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if !matches!(event, ui_handler::Event::Press) {
         return;
      }
      let Some(id) = STATE.with_borrow(|state| state.shown.as_ref().map(|(id, ..)| id.clone())) else {
         return;
      };
      show(None);
      if let Err(err) = insert_composer(&logic::mention(&id, Options::load().trailing_space)) {
         write(Level::Info, &format!("hc-fast-ping: could not type the mention: {}", err.name()));
      }
   }
}
