//! InvisibleChat: hides a secret message inside an ordinary one, in the same format Vencord's
//! and Equicord's InvisibleChat use, so people on either client can read each other.
//!
//! The lock button by the message box opens a dialog that types the finished message into the
//! box; nothing is sent until you press Enter. "Reveal hidden text" on a message's menu opens one
//! with your saved passwords, or asks for the password. With "Show opened messages" on, a line
//! under each hidden message shows what it says once a saved password fits.

mod logic;

use std::{
   cell::{
      Cell as Counter,
      RefCell,
   },
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::HideError;
use sunbird::plugin::{
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      add_message_action,
      choose,
      copy,
      decorate,
      insert_composer,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event as Gateway,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "savedPasswords",
      title = "Saved passwords",
      description = "Passwords tried on every hidden message, split by commas. The first one fills \
                     the password box when you hide a message",
      default = "password, Password"
   )]
   passwords:   String,
   #[setting(
      key = "showButton",
      title = "Button by the message box",
      description = "Show the lock button that opens the hide dialog",
      default = true
   )]
   button:      bool,
   #[setting(
      key = "autoReveal",
      title = "Show opened messages",
      description = "Show a line under each hidden message that a saved password opens, with what \
                     it says",
      default = true
   )]
   auto_reveal: bool,
   #[setting(
      key = "showLocked",
      title = "Mark locked messages",
      description = "Show a line under hidden messages that no saved password opens",
      default = true
   )]
   show_locked: bool,
   #[setting(
      key = "openedLabel",
      title = "Opened label",
      description = "Text in front of what a hidden message says",
      default = "Hidden message:"
   )]
   label:       String,
   #[setting(
      key = "lockedText",
      title = "Locked text",
      description = "The line under a hidden message no saved password opens",
      default = "Hidden message. Use Reveal hidden text on its menu to type the password"
   )]
   locked:      String,
   #[setting(
      key = "menuLabel",
      title = "Menu row label",
      description = "The row on a hidden message's menu",
      default = "Reveal hidden text"
   )]
   menu:        String,
   #[setting(
      key = "noCover",
      title = "No cover by default",
      description = "Start the hide dialog with the cover switched off, so the message is only \
                     invisible text",
      default = false
   )]
   no_cover:    bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Line,
   MessageCreate,
   MessageUpdate,
   Composer,
   Reveal,
   HideRoot,
   Cover,
   Secret,
   Password,
   Bare,
   HideCancel,
   HideInsert,
   OpenRoot,
   OpenPassword,
   OpenCancel,
   OpenGo,
   Quiet,
}

/// What a message turned out to hold.
#[derive(Clone)]
enum Seen {
   Plain,
   Locked,
   Open(String),
}

/// The hide dialog and what has been typed in it.
struct Writer {
   _dialog: Mounted,
   status:  Node,
   cover:   String,
   secret:  String,
   pass:    String,
   bare:    bool,
   _nodes:  Vec<Node>,
}

/// The password dialog for one hidden message.
struct Opener {
   _dialog: Mounted,
   status:  Node,
   go:      Node,
   id:      Option<u64>,
   text:    String,
   pass:    String,
   opened:  Option<String>,
   _nodes:  Vec<Node>,
}

#[derive(Default)]
struct State {
   seen:   HashMap<u64, Seen>,
   /// Messages whose cache rows were asked for already.
   read:   HashSet<u64>,
   writer: Option<Writer>,
   opener: Option<Opener>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static LINE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static SALTS: Counter<u64> = const { Counter::new(0) };
}

/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MAX_REMEMBERED: usize = 4000;

// A padlock.
const GLYPH: &str = "M7 10V7a5 5 0 0 1 10 0v3h1a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-9a1 1 \
                     0 0 1 1-1zm2 0h6V7a3 3 0 0 0-6 0z";

#[derive(sunbird_sdk::FromJson)]
struct Body {
   content: Option<String>,
}

fn saved() -> Vec<String> {
   logic::passwords(&Options::load().passwords)
}

fn classify(content: &str) -> Seen {
   if !logic::looks_hidden(content) {
      return Seen::Plain;
   }
   let passwords = saved();
   match logic::open(content, passwords.iter().map(String::as_str)) {
      Some(secret) => Seen::Open(secret),
      None => Seen::Locked,
   }
}

fn remember(id: u64, seen: Seen) {
   STATE.with_borrow_mut(|state| {
      if state.seen.len() >= MAX_REMEMBERED {
         state.seen.clear();
         state.read.clear();
      }
      state.seen.insert(id, seen);
   });
}

fn redraw(id: Option<u64>) {
   LINE.with_borrow(|line| {
      if let Some(line) = line {
         line.invalidate(id);
      }
   });
}

async fn cached_content(id: u64) -> Option<String> {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned();
   let rows = sql(query, vec![format!("%:{id:020}")]).await.ok()?;
   let text = match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => text,
      Cell::Blob(bytes) => String::from_utf8(bytes).ok()?,
      _ => return None,
   };
   Body::parse(&text)?.content
}

fn node(tag: Hook, component: &Component) -> Result<Node, String> {
   Node::create(tag.into(), component).map_err(|err| err.name().to_owned())
}

fn text(value: &str, style: TextStyle) -> Component {
   Component::Text(Text {
      value: value.to_owned(),
      style,
      color: None,
   })
}

fn input(initial: &str, placeholder: &str, multiline: bool) -> Component {
   Component::Input(Input {
      initial: initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style: InputStyle::Plain,
      multiline,
   })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn column() -> Component {
   Component::Column(Stack {
      gap:   Space::Sm,
      align: Align::Stretch,
      wrap:  false,
   })
}

fn row() -> Component {
   Component::Row(Stack {
      gap:   Space::Sm,
      align: Align::Center,
      wrap:  false,
   })
}

fn show_button() {
   BUTTON.set(None);
   if !Options::load().button {
      return;
   }
   let look = Component::Button(Button {
      label:    "Hide a message".to_owned(),
      icon:     Some(Icon::Svg(format!(
         r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="{GLYPH}"/></svg>"##
      ))),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   let made = node(Hook::Composer, &look).and_then(|node| {
      let mounted = mount(Slot::ComposerActions.name(), &node).map_err(|err| err.name().to_owned())?;
      Ok((node, mounted))
   });
   match made {
      Ok(button) => BUTTON.set(Some(button)),
      Err(err) => write(Level::Info, &format!("no composer button: {err}")),
   }
}

fn add_row() -> Result<(), String> {
   ROW.set(None);
   let action = MessageAction {
      row:         Choice {
         label:  Options::load().menu,
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(Hook::Reveal.into(), &action)
      .map_err(|err| format!("message row: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

fn open_writer() -> Result<(), String> {
   let options = Options::load();
   let pass = saved().into_iter().next().unwrap_or_default();
   let root = node(Hook::HideRoot, &column())?;
   let mut nodes = Vec::new();
   for (label, tag, component) in [
      ("Cover: what everyone sees", Hook::Cover, input("", "At least two words", false)),
      ("Secret: what the password opens", Hook::Secret, input("", "Your hidden message", true)),
      ("Password", Hook::Password, input(&pass, "Password", false)),
   ] {
      let heading = node(Hook::Quiet, &text(label, TextStyle::Label))?;
      let field = node(tag, &component)?;
      root.insert(&heading, None);
      root.insert(&field, None);
      nodes.push(heading);
      nodes.push(field);
   }
   let bare = node(Hook::Bare, &Component::Toggle(Toggle {
      label: "No cover: only invisible text".to_owned(),
      on:    options.no_cover,
   }))?;
   let status = node(
      Hook::Quiet,
      &text("Insert types it into the message box. Nothing is sent until you press Enter", TextStyle::Muted),
   )?;
   root.insert(&bare, None);
   root.insert(&status, None);
   nodes.push(bare);
   let footer = node(Hook::Quiet, &row())?;
   for (tag, label, style) in [
      (Hook::HideCancel, "Cancel", ButtonStyle::Secondary),
      (Hook::HideInsert, "Insert", ButtonStyle::Primary),
   ] {
      let part = node(tag, &button(label, style))?;
      footer.insert(&part, None);
      nodes.push(part);
   }
   let dialog = open_dialog(
      &Dialog {
         title:    "Hide a message".to_owned(),
         subtitle: Some("Readable by anyone with InvisibleChat and the password".to_owned()),
         size:     DialogSize::Medium,
      },
      &root,
      Some(&footer),
   )
   .map_err(|err| err.name().to_owned())?;
   nodes.push(root);
   nodes.push(footer);
   STATE.with_borrow_mut(|state| {
      state.writer = Some(Writer {
         _dialog: dialog,
         status,
         cover: String::new(),
         secret: String::new(),
         pass,
         bare: options.no_cover,
         _nodes: nodes,
      });
   });
   Ok(())
}

fn fresh_salt() -> [u8; 8] {
   let count = SALTS.get().wrapping_add(1);
   SALTS.set(count);
   let mut seed = now().to_le_bytes().to_vec();
   seed.extend_from_slice(&count.to_le_bytes());
   logic::salt(&seed)
}

/// Builds the message from the hide dialog and types it into the message box.
fn insert_hidden() {
   let outcome = STATE.with_borrow(|state| {
      let writer = state.writer.as_ref()?;
      let salt = fresh_salt();
      let made = if writer.bare {
         logic::hide_bare(&writer.secret, &writer.pass, salt)
      } else {
         logic::hide(&writer.secret, &writer.pass, writer.cover.trim(), salt, usize::from(salt[0]))
      };
      Some(match made {
         Err(HideError::Empty) => Err("Type a secret first"),
         Err(HideError::OneWord) => Err("The cover needs at least two words, or switch on No cover"),
         Ok(text) if !logic::fits(&text) => Err("Too long for one message. Shorten the secret or the cover"),
         Ok(text) => Ok(text),
      })
   });
   match outcome {
      Some(Ok(hidden)) => match insert_composer(&hidden) {
         Ok(()) => STATE.with_borrow_mut(|state| state.writer = None),
         Err(err) => toast(&format!("InvisibleChat: no message box here ({})", err.name())),
      },
      Some(Err(problem)) => STATE.with_borrow(|state| {
         if let Some(writer) = &state.writer {
            let _ = writer.status.update(&text(problem, TextStyle::Body));
         }
      }),
      None => {},
   }
}

fn open_opener(id: Option<u64>, content: String) -> Result<(), String> {
   let root = node(Hook::OpenRoot, &column())?;
   let intro = node(
      Hook::Quiet,
      &text("No saved password opens this message. Type the one it was hidden with", TextStyle::Muted),
   )?;
   let field = node(Hook::OpenPassword, &input("", "Password", false))?;
   let status = node(Hook::Quiet, &text("", TextStyle::Body))?;
   root.insert(&intro, None);
   root.insert(&field, None);
   root.insert(&status, None);
   let footer = node(Hook::Quiet, &row())?;
   let cancel = node(Hook::OpenCancel, &button("Close", ButtonStyle::Secondary))?;
   let go = node(Hook::OpenGo, &button("Reveal", ButtonStyle::Primary))?;
   footer.insert(&cancel, None);
   footer.insert(&go, None);
   let dialog = open_dialog(
      &Dialog {
         title:    "Reveal hidden text".to_owned(),
         subtitle: None,
         size:     DialogSize::Small,
      },
      &root,
      Some(&footer),
   )
   .map_err(|err| err.name().to_owned())?;
   STATE.with_borrow_mut(|state| {
      state.opener = Some(Opener {
         _dialog: dialog,
         status,
         go,
         id,
         text: content,
         pass: String::new(),
         opened: None,
         _nodes: vec![root, intro, field, footer, cancel],
      });
   });
   Ok(())
}

/// Reveal in the password dialog; once open, the same button copies.
fn try_password() {
   let opened = STATE.with_borrow_mut(|state| {
      let opener = state.opener.as_mut()?;
      if let Some(secret) = &opener.opened {
         copy(secret);
         toast("Hidden text copied");
         return None;
      }
      let Some(secret) = logic::open(&opener.text, [opener.pass.as_str()]) else {
         let _ = opener.status.update(&text("That password does not open it", TextStyle::Muted));
         return None;
      };
      let _ = opener.status.update(&text(&secret, TextStyle::Body));
      let _ = opener.go.update(&button("Copy", ButtonStyle::Primary));
      opener.opened = Some(secret.clone());
      Some((opener.id, secret))
   });
   if let Some((Some(id), secret)) = opened {
      remember(id, Seen::Open(secret));
      redraw(Some(id));
   }
}

async fn reveal_message(message: &Message) {
   let Some(content) = message.content() else {
      return;
   };
   let id = message.id();
   match classify(&content) {
      Seen::Open(secret) => {
         if let Some(id) = id {
            remember(id, Seen::Open(secret.clone()));
            redraw(Some(id));
         }
         let rows = vec![
            Choice {
               label:  "Copy".to_owned(),
               icon:   None,
               danger: false,
            },
            Choice {
               label:  "Close".to_owned(),
               icon:   None,
               danger: false,
            },
         ];
         if choose(Some("Hidden message".to_owned()), Some(secret.clone()), rows).await == Some(0) {
            copy(&secret);
            toast("Hidden text copied");
         }
      },
      Seen::Locked => {
         if let Err(err) = open_opener(id, content) {
            toast(&format!("InvisibleChat: {err}"));
         }
      },
      Seen::Plain => toast("Nothing hidden in this message"),
   }
}

struct InvisibleChat;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Hides secret text inside a message behind a password, readable by Vencord's and Equicord's InvisibleChat too",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for InvisibleChat {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      SUBSCRIPTIONS.set(vec![
         subscribe(Hook::MessageCreate.into(), Gateway::MessageCreate.name(), all)?,
         subscribe(Hook::MessageUpdate.into(), Gateway::MessageUpdate.name(), all)?,
      ]);
      let line = decorate(Hook::Line.into(), Decoration::MessageContentMarkup.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      LINE.set(Some(line));
      show_button();
      add_row()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      match key {
         OptionsKey::Button => show_button(),
         OptionsKey::Menu => {
            if let Err(err) = add_row() {
               toast(&format!("InvisibleChat: {err}"));
            }
         },
         OptionsKey::Passwords => {
            STATE.with_borrow_mut(|state| {
               state.seen.clear();
               state.read.clear();
            });
            redraw(None);
         },
         OptionsKey::AutoReveal | OptionsKey::ShowLocked | OptionsKey::Label | OptionsKey::Locked => {
            redraw(None);
         },
         OptionsKey::NoCover => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if !matches!(tag, Hook::MessageCreate | Hook::MessageUpdate) {
         return;
      }
      let (Some(id), Some(body)) = (payload.id(), Body::from_json(payload.json())) else {
         return;
      };
      // An edit without content (an embed loading) changes nothing hidden.
      let Some(content) = body.content else {
         return;
      };
      let seen = classify(&content);
      let shown = !matches!(seen, Seen::Plain);
      let was_shown = STATE.with_borrow(|state| {
         state.seen.get(&id).is_some_and(|old| !matches!(old, Seen::Plain))
      });
      remember(id, seen);
      if shown || was_shown {
         redraw(Some(id));
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let seen = STATE.with_borrow_mut(|state| {
         let seen = state.seen.get(&id).cloned();
         if seen.is_none() && state.read.insert(id) {
            defer(Hook::Line.into(), id);
         }
         seen
      })?;
      let options = Options::load();
      let text = match seen {
         Seen::Open(secret) if options.auto_reveal => {
            format!("{} {secret}", options.label.trim()).trim().to_owned()
         },
         Seen::Locked if options.show_locked => options.locked,
         _ => return None,
      };
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some(content) = cached_content(id).await else {
         return;
      };
      let seen = classify(&content);
      let shown = !matches!(seen, Seen::Plain);
      remember(id, seen);
      if shown {
         redraw(Some(id));
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message.content().is_some_and(|content| logic::looks_hidden(&content))
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      reveal_message(message).await;
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      match (tag, event) {
         (Hook::Composer, Event::Press) => {
            if let Err(err) = open_writer() {
               toast(&format!("InvisibleChat: {err}"));
            }
         },
         (Hook::HideRoot, Event::Dismissed) | (Hook::HideCancel, Event::Press) => {
            STATE.with_borrow_mut(|state| state.writer = None);
         },
         (Hook::Cover | Hook::Secret | Hook::Password, Event::Input(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(writer) = state.writer.as_mut() {
                  match tag {
                     Hook::Cover => writer.cover = value,
                     Hook::Secret => writer.secret = value,
                     _ => writer.pass = value,
                  }
               }
            });
         },
         (Hook::Bare, Event::Toggled(on)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(writer) = state.writer.as_mut() {
                  writer.bare = on;
               }
            });
         },
         (Hook::HideInsert, Event::Press) | (Hook::Cover | Hook::Password, Event::Submit(_)) => {
            insert_hidden();
         },
         (Hook::OpenRoot, Event::Dismissed) | (Hook::OpenCancel, Event::Press) => {
            STATE.with_borrow_mut(|state| state.opener = None);
         },
         (Hook::OpenPassword, Event::Input(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(opener) = state.opener.as_mut() {
                  opener.pass = value;
               }
            });
         },
         (Hook::OpenPassword, Event::Submit(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(opener) = state.opener.as_mut() {
                  opener.pass = value;
               }
            });
            try_password();
         },
         (Hook::OpenGo, Event::Press) => try_password(),
         _ => {},
      }
   }
}
