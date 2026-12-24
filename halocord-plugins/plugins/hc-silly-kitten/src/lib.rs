mod logic;

use std::cell::{
   Cell,
   RefCell,
};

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
   types::Place,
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
   #[choice(value = "off", label = "No button")]
   Off,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "kittenMode",
      title = "Kitten talk",
      description = "Turn what you send into kitten talk. /kitten switches it for this session",
      default = true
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
      description = "Where the on/off button sits. Pressing it switches kitten talk for this session, like the command does",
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
   /// The /kitten switch for this session, or the setting when it is unset.
   static FORCED: Cell<Option<bool>> = const { Cell::new(None) };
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

fn on(options: &Options) -> bool {
   FORCED.get().unwrap_or(options.on)
}

fn place_button(options: &Options) {
   SHOWN.set(None);
   let slot = match options.button {
      ButtonPlace::ChatBar => Slot::ComposerActions.name(),
      ButtonPlace::Header => Slot::HeaderActions.name(),
      ButtonPlace::Off => return,
   };
   let shown = on(options);
   let button = Component::Button(Button {
      label:    "Kitten".to_owned(),
      icon:     None,
      style:    ButtonStyle::Ghost,
      active:   shown,
      disabled: false,
   });
   let placed = Node::create(Hook::Button.into(), &button).and_then(|node| mount(slot, &node).map(|mounted| (node, mounted)));
   match placed {
      Ok(shownbutton) => SHOWN.set(Some(shownbutton)),
      Err(err) => write(Level::Info, &format!("silly-kitten: no kitten button: {}", err.name())),
   }
}

fn redraw_button() {
   let options = Options::load();
   let shown = on(&options);
   SHOWN.with_borrow(|held| {
      if let Some((node, _)) = held.as_ref() {
         let button = Component::Button(Button {
            label:    "Kitten".to_owned(),
            icon:     None,
            style:    ButtonStyle::Ghost,
            active:   shown,
            disabled: false,
         });
         let _ = node.update(&button);
      }
   });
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
   version: "0.1.0",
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
         OptionsKey::On => {
            FORCED.set(None);
            place_button(&options);
         },
         OptionsKey::Button => place_button(&options),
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
      if !on(&options) {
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
         let now_on = !on(&Options::load());
         FORCED.set(Some(now_on));
         redraw_button();
         toast(if now_on { "Kitten talk is on, nya~ :3" } else { "Kitten talk is off." });
      }
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      let now_on = !on(&Options::load());
      FORCED.set(Some(now_on));
      redraw_button();
      let said = if now_on { "Kitten talk is on, nya~ :3" } else { "Kitten talk is off." };
      Outcome::Reply(said.to_owned())
   }
}
