mod logic;
#[path = "../../shared/title_bar.rs"]
mod title_bar;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use exports::sunbird::plugin::ui_handler;
use logic::Dice;
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      declare,
   },
   host::now,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   types::{
      Icon,
      Place,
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ButtonPlace {
   #[choice(value = "chatBar", label = "Chat bar")]
   ChatBar,
   #[choice(value = "headerBar", label = "Header bar")]
   Header,
   #[choice(value = "channelToolbar", label = "Channel toolbar")]
   Toolbar,
   #[choice(value = "off", label = "Disabled")]
   Off,
}

const ICON_ON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#da373c" d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-2 15l-5-5 1.41-1.41L10 14.17l7.59-7.59L19 8l-9 9z"/></svg>"##;
const ICON_OFF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.42 0-8-3.58-8-8s3.58-8 8-8 8 3.58 8 8-3.58 8-8 8z"/></svg>"##;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "kittenMode",
      title = "Silly Kitten mode",
      description = "Turn what you send into kitten talk. The button and the command switch this too",
      default = false
   )]
   on:      bool,
   #[setting(
      key = "swapWords",
      title = "Swap words",
      description = "Swap words like you and hello for nyou and hewwo~",
      default = true
   )]
   swap:    bool,
   #[setting(
      key = "faceChance",
      title = "Face chance (%)",
      description = "How often a face follows a word. One face is always added at the end",
      default = 30.0
   )]
   chance:  f64,
   #[setting(
      key = "faces",
      title = "Faces",
      description = "Faces to pick from, split by spaces. Empty uses OwO UwU -w- :3 ;3c ;3 qwq 0w0 'w' -3-",
      default = ""
   )]
   faces:   String,
   #[setting(
      key = "skipPrefix",
      title = "Send as normal when it starts with",
      description = "A message starting with this goes out unchanged, without it. Empty turns this off",
      default = "\\"
   )]
   skip:    String,
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash to switch kitten talk. Empty turns the command off",
      default = "kitten"
   )]
   name:    String,
   #[setting(
      key = "buttonPlace",
      title = "Kitten button",
      description = "Where to show the on/off button",
      default = ButtonPlace::ChatBar
   )]
   button:  ButtonPlace,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Switch,
   Button,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static DICE: RefCell<Dice> = RefCell::new(Dice::new(now()));
   static SHOWN: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
}

fn place_command(typed: &str) {
   COMMAND.set(None);
   let name: String = typed
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   if name.is_empty() {
      return;
   }
   match declare(Hook::Switch.into(), &name, "Switch kitten talk on or off", None, &[]) {
      Ok(command) => COMMAND.set(Some(command)),
      Err(err) => toast(&format!("Silly Kitten: /{name} is unavailable ({err:?})")),
   }
}

fn look(place: ButtonPlace, on: bool) -> Component {
   let icon = if place == ButtonPlace::ChatBar {
      Icon::Svg(if on { ICON_ON } else { ICON_OFF }.to_owned())
   } else {
      Icon::Mana("EmojiPeople".to_owned())
   };
   Component::Button(Button {
      label:    if on { "Silly Kitten: ON" } else { "Silly Kitten: OFF" }.to_owned(),
      icon:     Some(icon),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn place_button(options: &Options) {
   SHOWN.set(None);
   if options.button == ButtonPlace::Off {
      return;
   }
   let placed = Node::create(Hook::Button.into(), &look(options.button, options.on)).and_then(|node| {
      let mounted = match options.button {
         ButtonPlace::Header => title_bar::attach(&node),
         ButtonPlace::Toolbar => mount(Slot::HeaderActions.name(), &node),
         ButtonPlace::ChatBar | ButtonPlace::Off => mount(Slot::ComposerActions.name(), &node),
      }?;
      Ok((node, mounted))
   });
   match placed {
      Ok(shown) => SHOWN.set(Some(shown)),
      Err(err) => write(Level::Info, &format!("silly-kitten: no kitten button: {}", err.name())),
   }
}

/// Turns kitten talk over, keeps it, and gives the new state.
fn switch() -> bool {
   let options = Options::load();
   let on = !options.on;
   if !settings::set("kittenMode", &SettingValue::Switch(on)) {
      write(Level::Warn, "silly-kitten: the switch could not be saved");
      return options.on;
   }
   SHOWN.with_borrow(|held| {
      if let Some((node, _)) = held {
         let _ = node.update(&look(options.button, on));
      }
   });
   on
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn percent(options: &Options) -> u64 {
   options.chance.round().clamp(0.0, 100.0) as u64
}

struct SillyKitten;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [messages],
   description: "Turns what you send into cute kitten talk with faces like :3 and UwU",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SillyKitten {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      let options = Options::load();
      place_command(&options.name);
      place_button(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::On | OptionsKey::Button => place_button(&options),
         _ => {},
      }
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      let skip = options.skip.trim();
      if !skip.is_empty()
         && let Some(rest) = text.strip_prefix(skip)
      {
         return Verdict::Replace(rest.to_owned());
      }
      if !options.on {
         return Verdict::Keep;
      }
      let faces = logic::faces(&options.faces);
      let changed = DICE.with_borrow_mut(|dice| {
         logic::kitten(&text, options.swap, percent(&options), &faces, dice)
      });
      if changed == text { Verdict::Keep } else { Verdict::Replace(changed) }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if tag == Hook::Button && matches!(event, ui_handler::Event::Press) {
         switch();
      }
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      let said = if switch() { "Kitten talk is on, nya~ :3" } else { "Kitten talk is off." };
      Outcome::Reply(said.to_owned())
   }
}
