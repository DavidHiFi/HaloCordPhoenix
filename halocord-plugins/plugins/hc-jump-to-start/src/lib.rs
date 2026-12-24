mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler,
};
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::get,
   host::sleep,
   json::Value,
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
      Component,
      Mounted,
      Node,
      Shortcut,
      add_shortcut,
      current_place,
      mount,
      navigate,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "button", title = "Show the button", description = "Put a jump to the first message button in the channel header", default = true)]
   button:  bool,
   #[setting(key = "command", title = "Add /jumptostart", description = "Jump to the first message of the open channel by command", default = true)]
   command: bool,
   #[setting(key = "keys", title = "Keys", description = "Like ctrl+home. Needs Ctrl or Alt. Empty turns the keys off", default = "")]
   keys:    String,
}

const BUTTON: u32 = 1;
const COMMAND: u32 = 2;
const KEYS: u32 = 3;

#[derive(Default)]
struct State {
   _button:  Option<(Node, Mounted)>,
   _command: Option<Command>,
   _keys:    Option<Mounted>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn button(wanted: bool) -> Option<(Node, Mounted)> {
   if !wanted {
      return None;
   }
   let look = Component::Button(Button {
      label:    "Jump to the first message".to_owned(),
      icon:     Some(Icon::Mana("ArrowLargeUp".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   Node::create(BUTTON, &look)
      .map_err(|err| err.name().to_owned())
      .and_then(|node| mount(Slot::HeaderActions.name(), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()))
      .inspect_err(|err| write(Level::Info, &format!("hc-jump-to-start: no header button: {err}")))
      .ok()
}

fn command(wanted: bool) -> Option<Command> {
   if !wanted {
      return None;
   }
   register(COMMAND, "jumptostart", "Jump to the first message in this channel", None)
      .inspect_err(|err| write(Level::Info, &format!("hc-jump-to-start: no /jumptostart: {err:?}")))
      .ok()
}

fn keys(text: &str) -> Option<Mounted> {
   if text.trim().is_empty() {
      return None;
   }
   let Some(keys) = logic::shortcut(text) else {
      toast(&format!("Jump to Start: \"{text}\" is not a key combination. Use one like ctrl+home"));
      return None;
   };
   add_shortcut(KEYS, &Shortcut { key: keys.key, ctrl: keys.ctrl, shift: keys.shift, alt: keys.alt })
      .inspect_err(|err| write(Level::Info, &format!("hc-jump-to-start: no keys: {}", err.name())))
      .ok()
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

async fn first_message(channel: u64) -> Result<Option<u64>, String> {
   let path = logic::first_path(channel);
   for attempt in 0..3 {
      let response = get(path.clone()).await.map_err(|err| format!("{err:?}"))?;
      match response.status {
         200..300 => {
            let page = Value::parse(&response.body).ok_or("Discord's answer is not JSON")?;
            let ids: Vec<u64> = page.items().iter().filter_map(|each| each.get("id").as_ref().and_then(snowflake)).collect();
            return Ok(logic::oldest(&ids));
         },
         429 if attempt < 2 => sleep(logic::retry_after_ms(&response.body)).await,
         403 => return Err("you can't read this channel's history".to_owned()),
         status => return Err(format!("Discord said {status}")),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

/// Jumps the open channel to its first message, and says what went wrong when it can't.
async fn jump(place: Place) -> Option<String> {
   let Some(channel) = place.channel else {
      return Some("Open a channel first.".to_owned());
   };
   match first_message(channel).await {
      Ok(Some(message)) => navigate(place.guild, channel, Some(message)).err().map(|err| format!("Could not jump there ({}).", err.name())),
      Ok(None) => Some("This channel has no messages yet.".to_owned()),
      Err(err) => Some(format!("Could not find the first message: {err}.")),
   }
}

struct JumpToStart;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read],
   description: "Jump to the first message in a channel, DM or thread",
   version: "0.1.1",
   author: "HaloCord (from Yapfast's Jump to start)",
)]
impl Plugin for JumpToStart {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state._button = button(options.button);
         state._command = command(options.command);
         state._keys = keys(&options.keys);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::Button => {
            state._button = None;
            state._button = button(options.button);
         },
         OptionsKey::Command => {
            state._command = None;
            state._command = command(options.command);
         },
         OptionsKey::Keys => {
            state._keys = None;
            state._keys = keys(&options.keys);
         },
      });
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, place: Place) {
      if !matches!(event, ui_handler::Event::Press) {
         return;
      }
      let place = if place.channel.is_some() { place } else { current_place() };
      if let Some(problem) = jump(place).await {
         toast(&problem);
      }
   }

   async fn command(_tag: u32, _args: String, place: Place) -> Outcome {
      jump(place).await.map_or(Outcome::None, Outcome::Reply)
   }
}
