//! Ingtoninator: adds "ington" to one word of each message you send.
//!
//! Equicord's version put an on/off button by the message box and changed the text before it
//! left. Here the same button sits in the composer actions where the build has them, `/ingtoninator`
//! flips it everywhere, and the send hook does the change.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use sunbird::plugin::{
   commands::{
      Command,
      CommandShape,
      Invocation,
      Outcome,
      declare_command,
   },
   host::{
      now,
      running_on,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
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
      toast,
   },
};
use sunbird_sdk::Slot;

const SEND: u32 = 0;
const COMMAND: u32 = 1;
const BUTTON: u32 = 2;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "On at start",
      description = "Change messages as soon as Discord opens. The button and /ingtoninator flip \
                     it until the next start",
      default = true
   )]
   on_at_start: bool,
   #[setting(
      key = "showIcon",
      title = "Button by the message box",
      description = "Show the on/off button next to the message box",
      default = true
   )]
   show_icon:   bool,
   #[setting(
      key = "chance",
      title = "Chance per message",
      description = "Percent of messages that get changed",
      default = 100.0
   )]
   chance:      f64,
   #[setting(
      key = "commandName",
      title = "Command name",
      description = "The slash command that turns it on or off",
      default = "ingtoninator"
   )]
   command:     String,
}

/// The composer button and the mount that keeps it drawn.
struct Toggle {
   node:     Node,
   _mounted: Mounted,
}

thread_local! {
   static ON: Cell<bool> = const { Cell::new(true) };
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static COMMAND_HANDLE: RefCell<Option<Command>> = const { RefCell::new(None) };
   static TOGGLE: RefCell<Option<Toggle>> = const { RefCell::new(None) };
}

// Two stacked letters with a small plus, read as "add a suffix".
const GLYPH: &str = "M4 6h7v2H8.5v8H11v2H4v-2h2.5V8H4zm9 4h2v3h3v2h-3v3h-2v-3h-3v-2h3z";

fn look(on: bool) -> Component {
   let state = if on { "on" } else { "off" };
   Component::Button(Button {
      label:    format!("Ingtoninator ({state})"),
      icon:     Some(Icon::Svg(format!(
         r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" fill-opacity="{}" d="{GLYPH}"/></svg>"##,
         if on { "1" } else { "0.45" }
      ))),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn show_button() {
   TOGGLE.set(None);
   if !Options::load().show_icon
      || !matches!(
         running_on(),
         Platform::Windows | Platform::Linux | Platform::Macos
      )
   {
      return;
   }
   let node = match Node::create(BUTTON, &look(ON.get())) {
      Ok(node) => node,
      Err(err) => {
         write(Level::Info, &format!("no composer button: {}", err.name()));
         return;
      },
   };
   match mount(Slot::ComposerActions.name(), &node) {
      Ok(mounted) => {
         TOGGLE.set(Some(Toggle {
            node,
            _mounted: mounted,
         }));
      },
      Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
   }
}

fn flip() -> bool {
   let on = !ON.get();
   ON.set(on);
   TOGGLE.with_borrow(|toggle| {
      if let Some(toggle) = toggle {
         let _ = toggle.node.update(&look(on));
      }
   });
   on
}

fn declare() -> Result<(), String> {
   let name = logic::command_name(&Options::load().command)
      .unwrap_or_else(|| "ingtoninator".to_owned());
   COMMAND_HANDLE.set(None);
   let command = declare_command(
      COMMAND,
      &name,
      "Turns Ingtoninator on or off",
      None,
      &CommandShape::Options(Vec::new()),
   )
   .map_err(|err| format!("/{name}: {err:?}"))?;
   COMMAND_HANDLE.set(Some(command));
   Ok(())
}

struct Ingtoninator;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Adds \"ington\" to one word of each message you send, with an on/off button",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Ingtoninator {
   async fn init() -> Result<(), String> {
      ON.set(Options::load().on_at_start);
      HOOK.set(Some(hook_send(SEND)));
      show_button();
      declare()
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::OnAtStart => {
            if ON.get() != settings.on_at_start {
               flip();
            }
         },
         OptionsKey::ShowIcon => show_button(),
         OptionsKey::Command => {
            if let Err(err) = declare() {
               toast(&format!("Ingtoninator: {err}"));
            }
         },
         OptionsKey::Chance => {},
      }
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      if !ON.get() {
         return Verdict::Keep;
      }
      let time = now();
      if !logic::lucky(time, Options::load().chance) {
         return Verdict::Keep;
      }
      match logic::ingtonate(&text, logic::roll(time)) {
         Some(changed) => Verdict::Replace(changed),
         None => Verdict::Keep,
      }
   }

   async fn invoked(_tag: u32, _invocation: Invocation, _place: Place) -> Outcome {
      let state = if flip() { "on" } else { "off" };
      Outcome::Reply(format!("Ingtoninator is {state}."))
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == BUTTON && matches!(event, Event::Press) {
         let state = if flip() { "on" } else { "off" };
         toast(&format!("Ingtoninator {state}"));
      }
   }
}
