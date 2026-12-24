mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler,
};
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      now,
      sleep,
   },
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
      current_place,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showButton", title = "Show the button", description = "Put a ghost typing toggle next to the message box", default = true)]
   button:  bool,
   #[setting(key = "command", title = "Add /ghosttyping", description = "Turn ghost typing on or off in the open channel by command", default = true)]
   command: bool,
   #[setting(
      key = "gapSeconds",
      title = "Seconds between pings",
      description = "How often Discord is told you are typing, from 3 to 9. Lower keeps the dots steadier",
      default = 8.0
   )]
   gap:     f64,
   #[setting(
      key = "stopAfterMinutes",
      title = "Stop by itself after (minutes)",
      description = "Switch ghost typing off in a channel after this long. 0 keeps it going until you switch it off",
      default = 0.0
   )]
   stop:    f64,
   #[setting(key = "announce", title = "Say when it switches", description = "Show a short note when ghost typing turns on or off", default = true)]
   announce: bool,
}

const BUTTON: u32 = 1;
const COMMAND: u32 = 2;
const TICK: u32 = 3;

const DOTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="#000" stroke-width="2" d="M5 5h14a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3Z"/><circle cx="8" cy="12" r="1.4"/><circle cx="12" cy="12" r="1.4"/><circle cx="16" cy="12" r="1.4"/></svg>"##;

#[derive(Default)]
struct State {
   /// Channels typing in, with when each should stop.
   channels: BTreeMap<u64, Option<u64>>,
   button:   Option<(Node, Mounted)>,
   command:  Option<Command>,
   /// Bumped to end an old ping loop.
   run:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(state: &State) -> Component {
   let here = current_place().channel.is_some_and(|channel| state.channels.contains_key(&channel));
   Component::Button(Button {
      label:    logic::label(here, state.channels.len()),
      icon:     Some(Icon::Svg(DOTS.to_owned())),
      style:    ButtonStyle::Icon,
      active:   here,
      disabled: false,
   })
}

impl State {
   fn refresh(&self) {
      if let Some((node, _)) = &self.button {
         let _ = node.update(&look(self));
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
      match Node::create(BUTTON, &look(self)).map_err(|err| err.to_string()).and_then(|node| {
         mount(Slot::ComposerActions.name(), &node)
            .map(|mounted| (node, mounted))
            .map_err(|err| err.name().to_owned())
      }) {
         Ok(held) => self.button = Some(held),
         Err(err) => write(Level::Info, &format!("no composer button: {err}")),
      }
   }

   fn place_command(&mut self, wanted: bool) {
      self.command = None;
      if wanted {
         match register(COMMAND, "ghosttyping", "Look like you are typing in this channel until you switch it off", None) {
            Ok(command) => self.command = Some(command),
            Err(err) => toast(&format!("Ghost Typing: /ghosttyping is unavailable ({err:?})")),
         }
      }
   }

   /// Turns `channel` on or off, starting the ping loop when the first one goes on.
   fn toggle(&mut self, channel: u64) -> bool {
      let on = if self.channels.remove(&channel).is_some() {
         false
      } else {
         self.channels.insert(channel, logic::deadline(now(), Options::load().stop));
         if self.channels.len() == 1 {
            self.run += 1;
            defer(TICK, self.run);
         }
         true
      };
      self.refresh();
      on
   }
}

fn switch(channel: Option<u64>) -> String {
   let Some(channel) = channel else {
      return "Open a channel first.".to_owned();
   };
   let on = STATE.with_borrow_mut(|state| state.toggle(channel));
   if on { "Ghost typing is on in this channel." } else { "Ghost typing is off in this channel." }.to_owned()
}

struct GhostTyping;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_write],
   description: "Look like you are typing in a channel for as long as you like",
   version: "0.1.0",
   author: "HaloCord (from TestCord's GhostTyping by sirphantom89)",
   enabled: false,
)]
impl Plugin for GhostTyping {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.show(options.button);
         state.place_command(options.command);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::Button => state.show(options.button),
         OptionsKey::Command => state.place_command(options.command),
         OptionsKey::Stop => {
            let at = now();
            for deadline in state.channels.values_mut() {
               *deadline = logic::deadline(at, options.stop);
            }
         },
         OptionsKey::Gap | OptionsKey::Announce => {},
      });
   }

   async fn command(_tag: u32, _args: String, place: Place) -> Outcome {
      Outcome::Reply(switch(place.channel))
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, place: Place) {
      if let ui_handler::Event::Press = event {
         let note = switch(place.channel.or(current_place().channel));
         if Options::load().announce {
            toast(&note);
         }
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      loop {
         let at = now();
         let channels: Vec<u64> = STATE.with_borrow_mut(|state| {
            if state.run != run {
               return Vec::new();
            }
            let before = state.channels.len();
            state.channels.retain(|_, deadline| deadline.is_none_or(|stop| stop > at));
            if state.channels.len() != before {
               state.refresh();
            }
            state.channels.keys().copied().collect()
         });
         if channels.is_empty() {
            return;
         }
         for channel in channels {
            let ping = Write { method: WriteMethod::Post, path: format!("/channels/{channel}/typing"), body: None };
            match send(ping).await {
               Ok(response) if (200..300).contains(&response.status) => {},
               Ok(response) => write(Level::Info, &format!("typing in {channel}: HTTP {}", response.status)),
               Err(err) => write(Level::Info, &format!("typing in {channel}: {err:?}")),
            }
         }
         STATE.with_borrow(State::refresh);
         sleep(logic::gap_ms(Options::load().gap)).await;
      }
   }
}
