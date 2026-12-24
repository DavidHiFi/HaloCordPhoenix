mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler,
   ui_handler,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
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
      key = "name",
      title = "Signature",
      description = "The line added under every message you send",
      default = "a chronic discord user"
   )]
   name:        String,
   #[setting(
      key = "textHeader",
      title = "Signature start",
      description = "Put before the signature. > makes it a quote, -# makes it small. Empty adds nothing",
      default = ">"
   )]
   text_header: String,
   #[setting(
      key = "isEnabled",
      title = "Start switched on",
      description = "Sign messages from the moment Discord opens",
      default = true
   )]
   is_enabled:  bool,
   #[setting(
      key = "remember",
      title = "Remember the toggle",
      description = "Keep the toggle on or off after Discord restarts",
      default = true
   )]
   remember:    bool,
   #[setting(
      key = "showIcon",
      title = "Show the button",
      description = "Put a signature toggle next to the message box",
      default = true
   )]
   show_icon:   bool,
   #[setting(
      key = "command",
      title = "Add /signature",
      description = "A command that turns the signature on or off",
      default = true
   )]
   command:     bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Command,
   Send,
}

const KEY: &str = "on";
const PEN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M3 17.3V21h3.7L17.8 9.9l-3.7-3.7L3 17.3Zm17.7-10.2a1 1 0 0 0 0-1.4l-2.4-2.4a1 1 0 0 0-1.4 0l-1.8 1.8 3.7 3.7 1.9-1.7ZM12 19h9v2h-9z"/></svg>"##;

fn look(on: bool) -> Component {
   let desktop = matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   );
   Component::Button(Button {
      label:    if on { "Signature (on)" } else { "Signature (off)" }.to_owned(),
      icon:     Some(if desktop {
         Icon::Svg(PEN.to_owned())
      } else {
         Icon::Mana("Id".to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

struct State {
   on:      bool,
   button:  Option<(Node, Mounted)>,
   command: Option<Command>,
   send:    Option<SendHook>,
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
      } else if self.button.is_none() {
         let made = Node::create(Hook::Button.into(), &look(self.on)).and_then(|node| {
            mount(Slot::ComposerActions.name(), &node)
               .map(|mounted| (node, mounted))
         });
         match made {
            Ok(button) => self.button = Some(button),
            Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
         }
      }
   }

   fn offer_command(&mut self, wanted: bool) {
      if !wanted {
         self.command = None;
      } else if self.command.is_none() {
         let declared = declare(
            Hook::Command.into(),
            "signature",
            "Turn your signature on or off",
            None,
            &[Parameter {
               name:        "value".to_owned(),
               description: "On or off. Leave it out to flip it".to_owned(),
               kind:        ParameterKind::Boolean,
               required:    false,
            }],
         );
         match declared {
            Ok(command) => self.command = Some(command),
            Err(err) => write(Level::Info, &format!("no /signature: {err:?}")),
         }
      }
   }
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State { on: false, button: None, command: None, send: None }) };
}

struct Signature;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Adds your signature under every message you send",
   version: "0.1.0",
   author: "HaloCord (from Equicord's Signature by Ven, Rini, ImBanana and KrystalSkull)",
   enabled: false,
)]
impl Plugin for Signature {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let saved = options.remember.then(|| storage::get(KEY)).flatten();
      let on = saved.map_or(options.is_enabled, |value| value == "true");
      STATE.with_borrow_mut(|state| {
         state.on = on;
         state.show(options.show_icon);
         state.offer_command(options.command);
         state.send = Some(hook_send(Hook::Send.into()));
      });
      Ok(())
   }

   fn send(_tag: Hook, text: String, _place: Place) -> messages_handler::Verdict {
      if !STATE.with_borrow(|state| state.on) {
         return messages_handler::Verdict::Keep;
      }
      let options = Options::load();
      match logic::sign(&text, &options.text_header, &options.name, logic::LIMIT) {
         Some(signed) => messages_handler::Verdict::Replace(signed),
         None => messages_handler::Verdict::Keep,
      }
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let asked = arguments.into_iter().find_map(|argument| match argument.value {
         Value::Boolean(flag) => Some(flag),
         _ => None,
      });
      let on = STATE.with_borrow_mut(|state| {
         let on = asked.unwrap_or(!state.on);
         state.set(on);
         on
      });
      Outcome::Reply(if on { "Signature enabled!" } else { "Signature disabled!" }.to_owned())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::IsEnabled => state.set(options.is_enabled),
         OptionsKey::ShowIcon => state.show(options.show_icon),
         OptionsKey::Command => state.offer_command(options.command),
         OptionsKey::Remember => {
            if options.remember {
               state.set(state.on);
            } else {
               storage::delete(KEY);
            }
         },
         OptionsKey::Name | OptionsKey::TextHeader => {},
      });
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if let (Hook::Button, ui_handler::Event::Press) = (tag, event) {
         STATE.with_borrow_mut(|state| {
            let on = !state.on;
            state.set(on);
         });
      }
   }
}
