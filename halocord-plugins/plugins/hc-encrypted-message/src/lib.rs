mod logic;
#[path = "../../shared/title_bar.rs"]
mod title_bar;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   messages_handler,
   rewrite_handler::Verdict,
   ui_handler,
};
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::{
      Body,
      Message,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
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
   rewrite::intercept,
   storage,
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
      copy,
      decorate,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ButtonPlace {
   #[choice(value = "chatbar", label = "By the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Hidden,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "location", title = "Where the lock button goes", description = "The button that turns scrambling on and off", default = ButtonPlace::ChatBar)]
   location:  ButtonPlace,
   #[setting(
      key = "autoDecrypt",
      title = "Unscramble by itself",
      description = "Show the plain text under every scrambled message you see, without using the message menu",
      default = false
   )]
   auto:      bool,
   #[setting(key = "showTechnique", title = "Show the technique number", description = "Add which of the 400 techniques a message used", default = false)]
   technique: bool,
   #[setting(key = "startOn", title = "Start switched on", description = "Scramble messages from the moment Discord opens", default = false)]
   start_on:  bool,
   #[setting(key = "remember", title = "Remember the toggle", description = "Keep scrambling on or off after Discord restarts", default = false)]
   remember:  bool,
   #[setting(key = "command", title = "Add /encrypt", description = "/encrypt turns scrambling on or off, and /encrypt some text sends just that text scrambled", default = true)]
   command:   bool,
}

const LINE: u32 = 1;
const DECRYPT: u32 = 2;
const COPY: u32 = 3;
const BUTTON: u32 = 4;
const COMMAND: u32 = 5;
const SEND: u32 = 6;
const LIVE: u32 = 7;
const HISTORY: u32 = 8;

const KEY: &str = "on";
const LOCKED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M17 9V7A5 5 0 0 0 7 7v2H5v13h14V9h-2Zm-8-2a3 3 0 0 1 6 0v2H9V7Zm4 10.7V19h-2v-1.3a2 2 0 1 1 2 0Z"/></svg>"##;
const OPEN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M9 9V7a3 3 0 0 1 5.8-1.1l1.9-.7A5 5 0 0 0 7 7v2H5v13h14V9H9Zm4 8.7V19h-2v-1.3a2 2 0 1 1 2 0Z"/></svg>"##;
/// How many unscrambled messages are kept for drawing.
const MOST_KEPT: usize = 500;

struct Shown {
   text:      String,
   technique: u32,
}

#[derive(Default)]
struct State {
   on:       bool,
   button:   Option<(Node, Mounted)>,
   line:     Option<Decorator>,
   actions:  Vec<Action>,
   send:     Option<SendHook>,
   command:  Option<Command>,
   live:     Vec<Subscription>,
   history:  Vec<Interceptor>,
   shown:    HashMap<u64, Shown>,
   /// Messages unscrambled by hand, so auto mode never hides them again.
   pinned:   Vec<u64>,
   counter:  u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Scramble messages (on)" } else { "Scramble messages (off)" }.to_owned(),
      icon:     Some(if !matches!(Options::load().location, ButtonPlace::ChatBar) {
         // The title bar and channel header draw only Discord's own icons.
         Icon::Mana(if on { "Lock" } else { "LockUnlocked" }.to_owned())
      } else {
         Icon::Svg(if on { LOCKED } else { OPEN }.to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn place(location: ButtonPlace, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   match location {
      ButtonPlace::HeaderBar => title_bar::attach(node),
      ButtonPlace::ChannelToolbar => mount(Slot::HeaderActions.name(), node),
      ButtonPlace::ChatBar | ButtonPlace::Hidden => mount(Slot::ComposerActions.name(), node),
   }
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

   fn place_button(&mut self, location: ButtonPlace) {
      self.button = None;
      if matches!(location, ButtonPlace::Hidden) {
         return;
      }
      match Node::create(BUTTON, &look(self.on)) {
         Ok(node) => match place(location, &node) {
            Ok(mounted) => self.button = Some((node, mounted)),
            Err(err) => write(Level::Info, &format!("no lock button: {}", err.name())),
         },
         Err(err) => write(Level::Info, &format!("no lock button: {err}")),
      }
   }

   fn place_command(&mut self, wanted: bool) {
      self.command = None;
      if !wanted {
         return;
      }
      match register(COMMAND, "encrypt", "Turn message scrambling on or off, or send the text after it scrambled", None) {
         Ok(command) => self.command = Some(command),
         Err(err) => toast(&format!("Encrypted Message: /encrypt is unavailable ({err:?})")),
      }
   }

   fn watch(&mut self, auto: bool) {
      self.live.clear();
      self.history.clear();
      if !auto {
         let pinned = std::mem::take(&mut self.pinned);
         self.shown.retain(|id, _| pinned.contains(id));
         self.pinned = pinned;
         redraw(self, None);
         return;
      }
      let all = Filter { channel: None, guild: None, author: None };
      for event in [Event::MessageCreate, Event::MessageUpdate] {
         match intercept(LIVE, event.name(), all) {
            Ok(hook) => self.live.push(hook),
            Err(err) => write(Level::Info, &format!("no live unscrambling: {}", err.name())),
         }
      }
      let route = |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      self.history = vec![
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Messages)),
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Pins)),
         intercept_responses(HISTORY, &route(None, Api::Search)),
      ];
   }

   fn remember(&mut self, id: u64, text: String, technique: u32) {
      if self.shown.len() >= MOST_KEPT
         && let Some(old) = self.shown.keys().find(|key| !self.pinned.contains(key)).copied()
      {
         self.shown.remove(&old);
      }
      self.shown.insert(id, Shown { text, technique });
      redraw(self, Some(id));
   }
}

fn redraw(state: &State, id: Option<u64>) {
   if let Some(line) = &state.line {
      line.invalidate(id);
   }
}

/// Unscrambles a message seen in passing, when auto mode is on.
fn learn(message: &Message) {
   let (Some(id), Some(content)) = (message.id(), message.content()) else {
      return;
   };
   if !logic::scrambled(&content) {
      return;
   }
   if let Some((text, technique)) = logic::auto_decrypt(&content) {
      STATE.with_borrow_mut(|state| state.remember(id, text, technique));
   }
}

struct EncryptedMessage;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages, rewrite, discord_write],
   description: "Scramble your messages so only people with this plugin can read them, and unscramble theirs",
   version: "0.2.0",
   author: "HaloCord (from TestCord's EncryptedMessage by Nightcord and x2b)",
   enabled: false,
)]
impl Plugin for EncryptedMessage {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let saved = options.remember.then(|| storage::get(KEY)).flatten();
      let on = saved.map_or(options.start_on, |value| value == "true");
      let line = decorate(LINE, Decoration::MessageContent.name(), 0).map_err(|err| format!("decoration: {}", err.name()))?;
      let row = |label: &str| MessageAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let actions = vec![
         add_message_action(DECRYPT, &row("Decrypt message")).map_err(|err| format!("message action: {}", err.name()))?,
         add_message_action(COPY, &row("Copy decrypted text")).map_err(|err| format!("message action: {}", err.name()))?,
      ];
      STATE.with_borrow_mut(|state| {
         state.on = on;
         state.line = Some(line);
         state.actions = actions;
         state.send = Some(hook_send(SEND));
         state.place_button(options.location);
         state.place_command(options.command);
         state.watch(options.auto);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::Location => state.place_button(options.location),
         OptionsKey::Auto => state.watch(options.auto),
         OptionsKey::Technique => redraw(state, None),
         OptionsKey::StartOn => state.set(options.start_on),
         OptionsKey::Remember => {
            if options.remember {
               state.set(state.on);
            } else {
               storage::delete(KEY);
            }
         },
         OptionsKey::Command => state.place_command(options.command),
      });
   }

   fn send(_tag: u32, text: String, _place: Place) -> messages_handler::Verdict {
      if !STATE.with_borrow(|state| state.on) || text.trim().is_empty() || logic::scrambled(&text) {
         return messages_handler::Verdict::Keep;
      }
      match scramble(&text) {
         Ok(scrambled) => messages_handler::Verdict::Replace(scrambled),
         Err(reason) => {
            toast(&reason);
            messages_handler::Verdict::Drop
         },
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let text = args.trim();
      if text.is_empty() {
         let on = STATE.with_borrow_mut(|state| {
            let on = !state.on;
            state.set(on);
            on
         });
         return Outcome::Reply(if on { "Scrambling is on." } else { "Scrambling is off." }.to_owned());
      }
      match scramble(text) {
         Ok(scrambled) => Outcome::Send(scrambled),
         Err(reason) => Outcome::Reply(reason),
      }
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         STATE.with_borrow_mut(|state| {
            let on = !state.on;
            state.set(on);
         });
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let technique = Options::load().technique;
      STATE.with_borrow(|state| {
         let shown = state.shown.get(&id)?;
         let text = if technique {
            format!("Decrypted (technique {}): {}", shown.technique, shown.text)
         } else {
            format!("Decrypted: {}", shown.text)
         };
         Some(Rendered { pieces: vec![Piece { text, color: None, icons: Vec::new() }], tint: None })
      })
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let Some(content) = message.content() else {
         return false;
      };
      if !logic::scrambled(&content) {
         return false;
      }
      match tag {
         COPY => message.id().is_some_and(|id| STATE.with_borrow(|state| state.shown.contains_key(&id))),
         _ => true,
      }
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(id), Some(content)) = (message.id(), message.content()) else {
         return;
      };
      if tag == COPY {
         if let Some(text) = STATE.with_borrow(|state| state.shown.get(&id).map(|shown| shown.text.clone())) {
            copy(&text);
            toast("Copied the decrypted text");
         }
         return;
      }
      let hide = STATE.with_borrow(|state| state.shown.contains_key(&id) && !Options::load().auto);
      if hide {
         STATE.with_borrow_mut(|state| {
            state.shown.remove(&id);
            state.pinned.retain(|kept| *kept != id);
            redraw(state, Some(id));
         });
         return;
      }
      match logic::auto_decrypt(&content) {
         Some((text, technique)) => STATE.with_borrow_mut(|state| {
            state.pinned.push(id);
            state.remember(id, text, technique);
         }),
         None => toast("Could not decrypt it: no technique fits"),
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(message) = payload.message() {
         learn(&message);
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            learn(&message);
         }
      }
      None
   }
}

/// Scrambles `text` with a fresh technique, or says why it cannot.
fn scramble(text: &str) -> Result<String, String> {
   let seed = STATE.with_borrow_mut(|state| {
      state.counter = state.counter.wrapping_add(1);
      now().wrapping_mul(31).wrapping_add(state.counter)
   });
   let scrambled = logic::encrypt(text, logic::pick(seed));
   let length = logic::length(&scrambled);
   if length > logic::MOST_LENGTH {
      return Err(format!("Too long to scramble ({length} of {} characters)", logic::MOST_LENGTH));
   }
   Ok(scrambled)
}
