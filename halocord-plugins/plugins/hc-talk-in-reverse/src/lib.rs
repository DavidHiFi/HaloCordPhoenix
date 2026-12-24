mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler,
   ui_handler,
};
use sunbird::plugin::{
   host::running_on,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   storage,
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showButton",
      title = "Show the button",
      description = "Put a reverse toggle next to the message box",
      default = true
   )]
   show_button: bool,
   #[setting(
      key = "startOn",
      title = "Start switched on",
      description = "Reverse messages from the moment Discord opens",
      default = false
   )]
   start_on:    bool,
   #[setting(
      key = "remember",
      title = "Remember the toggle",
      description = "Keep the toggle on or off after Discord restarts",
      default = false
   )]
   remember:    bool,
   #[setting(
      key = "keepWhole",
      title = "Keep mentions and links readable",
      description = "Move mentions, custom emoji, timestamps and links as one piece instead of spelling them backwards",
      default = false
   )]
   keep_whole:  bool,
}

const KEY: &str = "on";
const ARROWS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M7 7h11.6l-2.3-2.3 1.4-1.4L22.4 8l-4.7 4.7-1.4-1.4L18.6 9H7V7Zm10 10H5.4l2.3 2.3-1.4 1.4L1.6 16l4.7-4.7 1.4 1.4L5.4 15H17v2Z"/></svg>"##;

fn look(on: bool) -> Component {
   let desktop = matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   );
   Component::Button(Button {
      label:    if on { "Talk in reverse (on)" } else { "Talk in reverse (off)" }.to_owned(),
      icon:     Some(if desktop {
         Icon::Svg(ARROWS.to_owned())
      } else {
         Icon::Mana("AngleBrackets".to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

struct State {
   on:     bool,
   button: Option<(Node, Mounted)>,
   send:   Option<SendHook>,
}

impl State {
   fn set(&mut self, on: bool) {
      self.on = on;
      if Options::load().remember
         && let Err(err) = storage::set(KEY, if on { "true" } else { "false" })
      {
         write(Level::Warn, &format!("saving the toggle: {}", err.name()));
      }
      if let Some((node, _)) = &self.button {
         let _ = node.update(&look(on));
      }
   }

   fn show(&mut self, wanted: bool) {
      if !wanted {
         self.button = None;
         return;
      }
      if self.button.is_some() {
         return;
      }
      match Node::create(0, &look(self.on)) {
         Ok(node) => match mount(Slot::ComposerActions.name(), &node) {
            Ok(mounted) => self.button = Some((node, mounted)),
            Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
         },
         Err(err) => write(Level::Info, &format!("no composer button: {err}")),
      }
   }
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State { on: false, button: None, send: None }) };
}

struct TalkInReverse;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "A button that sends your messages backwards",
   version: "0.1.0",
   author: "HaloCord (from Equicord's TalkInReverse by Tolgchu)",
   enabled: false,
)]
impl Plugin for TalkInReverse {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let saved = options.remember.then(|| storage::get(KEY)).flatten();
      let on = saved.map_or(options.start_on, |value| value == "true");
      STATE.with_borrow_mut(|state| {
         state.on = on;
         state.show(options.show_button);
         state.send = Some(hook_send(0));
      });
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> messages_handler::Verdict {
      if !STATE.with_borrow(|state| state.on) || text.is_empty() {
         return messages_handler::Verdict::Keep;
      }
      messages_handler::Verdict::Replace(logic::reverse(&text, Options::load().keep_whole))
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::ShowButton => state.show(options.show_button),
         OptionsKey::StartOn => state.set(options.start_on),
         OptionsKey::Remember => {
            if options.remember {
               state.set(state.on);
            } else {
               storage::delete(KEY);
            }
         },
         OptionsKey::KeepWhole => {},
      });
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         STATE.with_borrow_mut(|state| {
            let on = !state.on;
            state.set(on);
         });
      }
   }
}
