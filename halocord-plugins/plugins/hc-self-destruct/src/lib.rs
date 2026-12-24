//! Self Destruct: while it is on, each message you send is deleted after the wait you set.
//!
//! It also does what Time Delete and Time-a-log did: a clock button in the header, a command, and
//! a small stand-in left where a deleted message was.

mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::BTreeSet,
};

use exports::sunbird::plugin::{
   messages_handler,
   ui_handler,
};
use logic::Timers;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   settings,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      add_message_action,
      decorate,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Chat bar")]
   Chatbar,
   #[choice(value = "headerbar", label = "Header bar")]
   Headerbar,
   #[choice(value = "channeltoolbar", label = "Channel toolbar")]
   Channeltoolbar,
   #[choice(value = "disabled", label = "Disabled")]
   Disabled,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Button location",
      description = "Where to show the button",
      default = Location::Chatbar
   )]
   location:    Location,
   #[setting(
      key = "active",
      title = "Self destruct on",
      description = "SelfDestruct active (toggle in chat bar)",
      default = false
   )]
   active:      bool,
   #[setting(
      key = "delay",
      title = "Delete after (seconds)",
      description = "How long each message stays up while self destruct is on. At most 3600",
      default = 30.0
   )]
   delay:       f64,
   #[setting(
      key = "showTimer",
      title = "Show a countdown",
      description = "Write how long is left under each message that will be deleted",
      default = true
   )]
   show_timer:  bool,
   #[setting(
      key = "timerColor",
      title = "Countdown colour",
      description = "Hex colour of the countdown, like #ed4245",
      default = "#ed4245"
   )]
   color:       String,
   #[setting(
      key = "keepAction",
      title = "Keep this message",
      description = "Add a message action that stops one message from being deleted",
      default = true
   )]
   keep_action: bool,
   #[setting(
      key = "useMarker",
      title = "Leave a stand-in",
      description = "Send a tiny silent \u{2093} once a message is deleted, so message loggers match that instead",
      default = false
   )]
   marker:      bool,
   #[setting(
      key = "deleteReplacementMarker",
      title = "Delete the stand-in too",
      description = "Remove the \u{2093} right after it is sent instead of leaving it in chat",
      default = false
   )]
   drop_marker: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Send,
   MessageCreate,
   Countdown,
   Timer,
   Tick,
   Keep,
   Command,
}

const BOMB: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 2a8 8 0 1 1 0 16 8 8 0 0 1 0-16Zm-1 3v6l5 3 1-1.7-4-2.4V7h-2Z"/></svg>"##;

#[derive(Default)]
struct State {
   on:      bool,
   header:  bool,
   timers:  Timers,
   command: Option<Command>,
   /// Deleted messages whose stand-in is on its way and goes too.
   markers: BTreeSet<u64>,
   button:  Option<(Node, Mounted)>,
   line:    Option<Decorator>,
   keep:    Option<Action>,
   send:    Option<SendHook>,
   hooks:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static TICKING: Cell<bool> = const { Cell::new(false) };
}

/// The button. The header only draws Discord's own icons, so it gets Discord's clock there.
fn look(on: bool, header: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Self destruct (on)" } else { "Self destruct (off)" }.to_owned(),
      icon:     Some(if header { Icon::Mana("Clock".to_owned()) } else { Icon::Svg(BOMB.to_owned()) }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn color(hex: &str) -> Option<u32> {
   let hex = hex.trim().trim_start_matches('#');
   (hex.len() == 6)
      .then(|| u32::from_str_radix(hex, 16).ok())
      .flatten()
      .map(|rgb| 0xFF00_0000 | rgb)
}

impl State {
   fn set(&mut self, on: bool) {
      self.on = on;
      if let Some((node, _)) = &self.button {
         let _ = node.update(&look(on, self.header));
      }
   }

   fn show(&mut self, location: Location) {
      self.button = None;
      // Phoenix has one channel header, so the header bar and channel toolbar both land there.
      let slot = match location {
         Location::Disabled => return,
         Location::Chatbar => Slot::ComposerActions,
         Location::Headerbar | Location::Channeltoolbar => Slot::HeaderActions,
      };
      self.header = slot == Slot::HeaderActions;
      match Node::create(Hook::Button.into(), &look(self.on, self.header)) {
         Ok(node) => match mount(slot.name(), &node) {
            Ok(mounted) => self.button = Some((node, mounted)),
            Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
         },
         Err(err) => write(Level::Info, &format!("no composer button: {err}")),
      }
   }

   fn keep_row(&mut self, wanted: bool) {
      self.keep = None;
      if !wanted {
         return;
      }
      let row = MessageAction {
         row:         Choice { label: "Keep this message".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_message_action(Hook::Keep.into(), &row) {
         Ok(action) => self.keep = Some(action),
         Err(err) => write(Level::Info, &format!("no keep action: {}", err.name())),
      }
   }

   fn redraw(&self, id: Option<u64>) {
      if let Some(line) = &self.line {
         line.invalidate(id);
      }
   }
}

fn start_ticking() {
   if !TICKING.replace(true) {
      defer(Hook::Tick.into(), 0);
   }
}

/// Turns it on or off from the button or the command, and keeps the setting in step.
fn toggle() -> bool {
   let on = STATE.with_borrow_mut(|state| {
      let on = !state.on;
      state.set(on);
      on
   });
   settings::set("active", &settings::Value::Switch(on));
   on
}

/// Sends the stand-in for the deleted message `id`.
async fn stand_in(channel: u64, id: u64, drop_it: bool) {
   if drop_it {
      STATE.with_borrow_mut(|state| state.markers.insert(id));
   }
   sleep(50).await;
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::marker_body(id)),
   };
   let sent = matches!(send(request).await, Ok(response) if (200..300).contains(&response.status));
   if !sent {
      write(Level::Info, "no stand-in was sent");
      STATE.with_borrow_mut(|state| state.markers.remove(&id));
   }
}

async fn delete(channel: u64, id: u64) {
   let request = Write {
      method: WriteMethod::Delete,
      path:   format!("/channels/{channel}/messages/{id}"),
      body:   None,
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {
         let options = Options::load();
         if options.marker {
            stand_in(channel, id, options.drop_marker).await;
         }
      },
      Ok(response) if response.status == 404 => {},
      Ok(response) => {
         toast(&format!("Self Destruct: Discord kept a message ({})", response.status));
      },
      Err(err) => toast(&format!("Self Destruct: couldn't delete a message: {}", err.name())),
   }
}

struct SelfDestruct;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, messages, discord_write],
   enabled: false,
   warning: "Deletes your own messages after the wait you set while its button is on",
   description: "A button and /selfdestruct that delete each message you send after a wait, with a countdown",
   version: "0.3.0",
   author: "DavidHiFi",
)]
impl Plugin for SelfDestruct {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)
         .map_err(|err: GatewayError| format!("messages: {}", err.name()))?;
      let line = decorate(Hook::Countdown.into(), Decoration::MessageContent.name(), -20)
         .map_err(|err| format!("countdown: {}", err.name()))?;
      let about = "Switch deleting your messages after a wait on or off";
      let command = declare(Hook::Command.into(), "selfdestruct", about, None, &[])
         .inspect_err(|err| write(Level::Info, &format!("no /selfdestruct: {err:?}")))
         .ok();
      STATE.with_borrow_mut(|state| {
         state.command = command;
         state.hooks = vec![hook];
         state.line = Some(line);
         state.send = Some(hook_send(Hook::Send.into()));
         state.on = options.active;
         state.show(options.location);
         state.keep_row(options.keep_action);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::Location => state.show(options.location),
         OptionsKey::Active => state.set(options.active),
         OptionsKey::KeepAction => state.keep_row(options.keep_action),
         OptionsKey::ShowTimer | OptionsKey::Color => state.redraw(None),
         OptionsKey::Delay | OptionsKey::Marker | OptionsKey::DropMarker => {},
      });
   }

   async fn ui_event(_tag: Hook, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         let on = toggle();
         toast(if on { "Self destruct on" } else { "Self destruct off" });
      }
   }

   fn send(_tag: Hook, _text: String, place: Place) -> messages_handler::Verdict {
      if let Some(channel) = place.channel {
         STATE.with_borrow_mut(|state| {
            if state.on {
               state.timers.sent(channel, now());
            }
         });
      }
      messages_handler::Verdict::Keep
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let (Some(me), Some(author)) = (current_user(), payload.author()) else {
         return;
      };
      let (Some(id), Some(channel)) = (payload.id(), payload.channel()) else {
         return;
      };
      if me != author {
         return;
      }
      if payload.content().as_deref() == Some(logic::MARKER) {
         let nonce = payload.json().get("nonce").and_then(|nonce| nonce.text());
         if let Some(original) = nonce.and_then(|nonce| nonce.parse::<u64>().ok()) {
            if STATE.with_borrow_mut(|state| state.markers.remove(&original)) {
               sleep(50).await;
               let path = format!("/channels/{channel}/messages/{id}");
               let _ = send(Write { method: WriteMethod::Delete, path, body: None }).await;
            }
            return;
         }
      }
      let wait = logic::wait_ms(Options::load().delay);
      let armed = STATE.with_borrow_mut(|state| state.timers.arrived(id, channel, now(), wait));
      if armed {
         defer(Hook::Timer.into(), id);
         start_ticking();
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Timer => {
            let Some((_, due)) = STATE.with_borrow(|state| state.timers.due(id)) else {
               return;
            };
            let wait = due.saturating_sub(now()).min(logic::MAX_SECS * 1000);
            sleep(wait as u32).await;
            let channel = STATE.with_borrow_mut(|state| {
               let channel = state.timers.due(id).map(|(channel, _)| channel);
               state.timers.cancel(id);
               channel
            });
            if let Some(channel) = channel {
               delete(channel, id).await;
            }
         },
         Hook::Tick => loop {
            sleep(1000).await;
            let busy = STATE.with_borrow(|state| {
               state.redraw(None);
               state.timers.any()
            });
            if !busy {
               TICKING.set(false);
               return;
            }
         },
         _ => {},
      }
   }

   async fn command_with(_tag: Hook, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      Outcome::Reply(if toggle() {
         let seconds = logic::wait_ms(Options::load().delay) / 1000;
         format!("Self destruct is on: your messages go after {seconds} seconds.")
      } else {
         "Self destruct is off.".to_owned()
      })
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.show_timer {
         return None;
      }
      let (_, due) = STATE.with_borrow(|state| state.timers.due(id))?;
      let text = format!("Deletes in {}", logic::left(due.saturating_sub(now())));
      Some(Rendered {
         pieces: vec![Piece { text, color: color(&options.color), icons: Vec::new() }],
         tint:   None,
      })
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message
         .id()
         .is_some_and(|id| STATE.with_borrow(|state| state.timers.due(id).is_some()))
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      if STATE.with_borrow_mut(|state| {
         let kept = state.timers.cancel(id);
         state.redraw(Some(id));
         kept
      }) {
         toast("This message stays");
      }
   }
}
