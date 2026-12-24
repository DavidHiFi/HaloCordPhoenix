mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   entities::Message,
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      hide_message,
      rename_user,
   },
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      add_message_action,
      current_place,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Enable fake permissions in right-click menu",
      description = "Adds the moderator rows to a person's and a message's menu in servers. Nothing is sent: every action only changes your own screen",
      default = false
   )]
   enabled: bool,
}

const DELETE: u32 = 1;
const RENAME: u32 = 10;
const MUTE: u32 = 11;
const DEAFEN: u32 = 12;
const DISCONNECT: u32 = 13;
const TIMEOUT: u32 = 14;
const KICK: u32 = 15;
const BAN: u32 = 16;
const USER_ROWS: [(u32, &str, bool); 7] = [
   (RENAME, "Change Nickname", false),
   (MUTE, "Server Mute", true),
   (DEAFEN, "Server Deafen", true),
   (DISCONNECT, "Disconnect", true),
   (TIMEOUT, "Timeout", true),
   (KICK, "Kick", true),
   (BAN, "Ban", true),
];

const DIALOG: u32 = 20;
const TEXT: u32 = 21;
const REASON: u32 = 22;
const CANCEL: u32 = 23;
const CONFIRM: u32 = 24;
const BAN_REASON: u32 = 100;
const BAN_DELETE: u32 = 200;
const DURATION: u32 = 300;

enum Kind {
   Rename { guild: u64 },
   Kick,
   Ban { reason: Option<usize>, delete: usize, reasons: Vec<Node>, deletes: Vec<Node> },
   Timeout { length: usize, lengths: Vec<Node> },
}

/// An open moderation box, for one person.
struct Form {
   user:    u64,
   kind:    Kind,
   text:    String,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   rows:      Vec<Action>,
   form:      Option<Form>,
   /// Fake nicknames, each kept on screen by its override.
   nicks:     HashMap<u64, LocalOverride>,
   /// Fake deleted messages.
   deleted:   Vec<LocalOverride>,
   muted:     HashSet<u64>,
   deafened:  HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

/// Adds the rows while the setting is on, and takes them and every fake change down while it is off.
fn place_rows(enabled: bool) {
   let mut rows = Vec::new();
   if enabled {
      let row = MessageAction { row: choice("Delete message", true), priority: 0, conditional: false, children: Vec::new() };
      match add_message_action(DELETE, &row) {
         Ok(action) => rows.push(action),
         Err(err) => write(Level::Info, &format!("hc-fake-perm: no message row: {}", err.name())),
      }
      for (tag, label, danger) in USER_ROWS {
         let row = MenuAction { row: choice(label, danger), priority: 0, conditional: true, children: Vec::new() };
         match add_menu_action(tag, MenuTarget::User, &row) {
            Ok(action) => rows.push(action),
            Err(err) => write(Level::Info, &format!("hc-fake-perm: no {label} row: {}", err.name())),
         }
      }
   }
   STATE.with_borrow_mut(|state| {
      state.rows = rows;
      if !enabled {
         *state = State::default();
      }
   });
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(DIALOG, &Component::Text(Text { value: value.to_owned(), style, color: None }))
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
}

fn input(tag: u32, initial: &str, multiline: bool) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Input(Input { initial: initial.to_owned(), placeholder: String::new(), style: InputStyle::Plain, multiline }),
   )
}

fn stack(row: bool) -> Result<Node, UiError> {
   let layout = Stack { gap: Space::Sm, align: Align::Stretch, wrap: row };
   Node::create(DIALOG, &if row { Component::Row(layout) } else { Component::Column(layout) })
}

/// A row of buttons where the picked one is filled, like the original's radio list and length bar.
fn options(parent: &Node, base: u32, list: &[&str], picked: Option<usize>, row: bool) -> Result<Vec<Node>, UiError> {
   let holder = stack(row)?;
   let mut nodes = Vec::new();
   for (index, label) in list.iter().enumerate() {
      let node = button(base + index as u32, label, pick_style(picked == Some(index)))?;
      holder.insert(&node, None);
      nodes.push(node);
   }
   parent.insert(&holder, None);
   Ok(nodes)
}

fn pick_style(picked: bool) -> ButtonStyle {
   if picked { ButtonStyle::Primary } else { ButtonStyle::Secondary }
}

fn restyle(nodes: &[Node], list: &[&str], picked: Option<usize>) {
   for (index, (node, label)) in nodes.iter().zip(list).enumerate() {
      let _ = node.update(&Component::Button(Button {
         label:    (*label).to_owned(),
         icon:     None,
         style:    pick_style(picked == Some(index)),
         active:   false,
         disabled: false,
      }));
   }
}

fn open_form(user: u64, tag: u32) {
   if STATE.with_borrow(|state| state.form.is_some()) {
      return;
   }
   let guild = current_place().guild;
   if tag == RENAME && guild.is_none() {
      toast("Open a server to change a nickname");
      return;
   }
   let built = (|| -> Result<Form, UiError> {
      let root = stack(false)?;
      let (title, confirm, kind) = match tag {
         RENAME => {
            let guild = guild.unwrap_or_default();
            root.insert(&text("Nickname", TextStyle::Label)?, None);
            root.insert(&input(TEXT, "", false)?, None);
            ("Change Nickname", ("Apply", ButtonStyle::Primary), Kind::Rename { guild })
         },
         KICK => {
            root.insert(
               &text(
                  "Are you sure you want to kick them from the server? They will be able to return with a new invitation.",
                  TextStyle::Body,
               )?,
               None,
            );
            root.insert(&text("Reason for kick", TextStyle::Label)?, None);
            root.insert(&input(REASON, "", true)?, None);
            ("Kick from server", ("Kick", ButtonStyle::Danger), Kind::Kick)
         },
         BAN => {
            root.insert(&text("Reason", TextStyle::Label)?, None);
            let reasons = options(&root, BAN_REASON, &logic::BAN_REASONS, None, false)?;
            root.insert(&input(REASON, "", true)?, None);
            root.insert(&text("Delete messages", TextStyle::Label)?, None);
            let deletes = options(&root, BAN_DELETE, &logic::DELETE_OPTIONS, Some(logic::DELETE_DEFAULT), true)?;
            let kind = Kind::Ban { reason: None, delete: logic::DELETE_DEFAULT, reasons, deletes };
            ("Ban?", ("Ban", ButtonStyle::Danger), kind)
         },
         _ => {
            root.insert(
               &text(
                  "Temporarily timed out members cannot send messages or react in text channels. They are also not allowed to join voice or conference channels.",
                  TextStyle::Body,
               )?,
               None,
            );
            root.insert(&text("Duration", TextStyle::Label)?, None);
            let lengths = options(&root, DURATION, &logic::TIMEOUTS, Some(0), true)?;
            root.insert(&text("Reason", TextStyle::Label)?, None);
            root.insert(&input(REASON, "", true)?, None);
            ("Timeout", ("Timeout", ButtonStyle::Danger), Kind::Timeout { length: 0, lengths })
         },
      };
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Ghost)?, None);
      footer.insert(&button(CONFIRM, confirm.0, confirm.1)?, None);
      let dialog = Dialog { title: title.to_owned(), subtitle: None, size: DialogSize::Small };
      let mounted = open_dialog(&dialog, &root, Some(&footer))?;
      Ok(Form { user, kind, text: String::new(), _dialog: mounted })
   })();
   match built {
      Ok(form) => STATE.with_borrow_mut(|state| state.form = Some(form)),
      Err(err) => toast(&format!("Fake Perm: could not open ({})", err.name())),
   }
}

fn close() {
   STATE.with_borrow_mut(|state| state.form = None);
}

/// What the confirm button does: changes this screen only, then closes the box.
async fn confirm() {
   let Some(form) = STATE.with_borrow_mut(|state| state.form.take()) else { return };
   match form.kind {
      Kind::Rename { guild } => {
         let nick = logic::clip_nick(&form.text);
         STATE.with_borrow_mut(|state| state.nicks.remove(&form.user));
         if !nick.is_empty() {
            match rename_user(form.user, Some(guild), nick.clone()).await {
               Ok(kept) => {
                  STATE.with_borrow_mut(|state| state.nicks.insert(form.user, kept));
               },
               Err(err) => {
                  toast(&format!("Could not change the nickname: {err}"));
                  return;
               },
            }
         }
         toast(&logic::renamed(&nick));
      },
      Kind::Kick => toast("Kicked (local)"),
      Kind::Ban { reason: None, .. } => {
         toast("Select a reason");
         STATE.with_borrow_mut(|state| state.form = Some(form));
      },
      Kind::Ban { .. } => toast("Banned (local)"),
      Kind::Timeout { length, .. } => toast(&format!("Timed out for {} (local)", logic::TIMEOUTS[length])),
   }
}

/// The index `tag` picks in a list of `len` buttons tagged from `base`.
fn index(tag: u32, base: u32, len: usize) -> Option<usize> {
   tag.checked_sub(base).map(|at| at as usize).filter(|at| *at < len)
}

fn pick(tag: u32) {
   STATE.with_borrow_mut(|state| {
      let Some(form) = state.form.as_mut() else { return };
      match &mut form.kind {
         Kind::Ban { reason, delete, reasons, deletes } => {
            if let Some(at) = index(tag, BAN_REASON, logic::BAN_REASONS.len()) {
               *reason = Some(at);
               restyle(reasons, &logic::BAN_REASONS, *reason);
            } else if let Some(at) = index(tag, BAN_DELETE, logic::DELETE_OPTIONS.len()) {
               *delete = at;
               restyle(deletes, &logic::DELETE_OPTIONS, Some(at));
            }
         },
         Kind::Timeout { length, lengths } => {
            if let Some(at) = index(tag, DURATION, logic::TIMEOUTS.len()) {
               *length = at;
               restyle(lengths, &logic::TIMEOUTS, Some(at));
            }
         },
         _ => {},
      }
   });
}

fn flip(set: fn(&mut State) -> &mut HashSet<u64>, user: u64, on: &str, off: &str) {
   let now_on = STATE.with_borrow_mut(|state| {
      let set = set(state);
      if set.remove(&user) {
         false
      } else {
         set.insert(user);
         true
      }
   });
   toast(if now_on { on } else { off });
}

struct FakePerm;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   enabled: false,
   description: "Visually simulates moderation options in the right-click menu. No real action",
   version: "0.2.0",
   author: "HaloCord (from TestCord's FakePerm)",
)]
impl Plugin for FakePerm {
   async fn init() -> Result<(), String> {
      place_rows(Options::load().enabled);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Enabled) {
         place_rows(options.enabled);
         toast(if options.enabled { "Fake Perm on" } else { "Fake Perm off" });
      }
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, _id: u64) -> bool {
      matches!(target, MenuTarget::User) && current_place().guild.is_some()
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      if tag != DELETE {
         return;
      }
      if current_place().guild.is_none() {
         toast("Fake Perm works in servers only");
         return;
      }
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         toast("This message has no id to delete");
         return;
      };
      match hide_message(channel, id).await {
         Ok(kept) => {
            STATE.with_borrow_mut(|state| state.deleted.push(kept));
            toast("Message deleted (local)");
         },
         Err(err) => toast(&format!("Could not delete it: {err}")),
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      if !matches!(target, MenuTarget::User) {
         return;
      }
      match tag {
         MUTE => flip(|state| &mut state.muted, id, "Server muted (local)", "Server mute removed (local)"),
         DEAFEN => flip(|state| &mut state.deafened, id, "Server deafened (local)", "Server deafen removed (local)"),
         DISCONNECT => toast("Disconnected from voice (local)"),
         RENAME | TIMEOUT | KICK | BAN => open_form(id, tag),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (TEXT | REASON, ui_handler::Event::Input(value)) => STATE.with_borrow_mut(|state| {
            if let Some(form) = state.form.as_mut() {
               form.text = value;
            }
         }),
         (TEXT, ui_handler::Event::Submit(_)) | (CONFIRM, ui_handler::Event::Press) => confirm().await,
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => close(),
         (BAN_REASON.., ui_handler::Event::Press) => pick(tag),
         _ => {},
      }
   }
}
