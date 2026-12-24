//! Local Message Edit (TestCord's localmessageedit): edit or delete any message
//! on your screen only, to show what a modified client looks like.
//!
//! Nothing is sent to Discord. Edits are kept for this run only, like the
//! original, and are put into live messages and loaded history as they arrive.
//! Restoring puts the text Discord sent back through a local update; a message
//! already drawn may keep the edited text until its channel reloads. The
//! original also forced every permission check to pass in the web client; a
//! Phoenix plugin cannot do that, and it is not needed to change a display.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use exports::sunbird::plugin::ui_handler;
use logic::Edit;
use sunbird::plugin::{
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
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      enqueue_update,
      hide_message,
      intercept,
   },
   stores::find_message,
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
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      add_message_action,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

const ROW_EDIT: u32 = 1;
const ROW_DELETE: u32 = 2;
const ROW_RESTORE: u32 = 3;
const ROW_AGAIN: u32 = 4;
const TAG_CREATE: u32 = 20;
const TAG_UPDATE: u32 = 21;
const TAG_HISTORY: u32 = 22;
const TAG_PINS: u32 = 23;
const TAG_SEARCH: u32 = 24;
const DIALOG: u32 = 10;
const ENTRY: u32 = 11;
const SAVE: u32 = 12;
const CANCEL: u32 = 13;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "editRow",
      title = "Edit row",
      description = "A row on a message's menu that changes its text on your screen only",
      default = true
   )]
   edit_row:  bool,
   #[setting(
      key = "deleteRow",
      title = "Delete locally row",
      description = "A row on a message's menu that hides it on your screen only",
      default = true
   )]
   delete_row: bool,
   #[setting(
      key = "restoreRow",
      title = "Restore row",
      description = "A row on a changed message's menu that puts the original back",
      default = true
   )]
   restore_row: bool,
}

struct Editing {
   channel:  u64,
   message:  u64,
   typed:    String,
   original: String,
   _dialog:  Option<Mounted>,
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   replies: Vec<Interceptor>,
   rows:    Vec<Action>,
   edits:   Vec<Edit>,
   hidden:  Vec<(String, LocalOverride)>,
   editing: Option<Editing>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn apply(message: &Message) {
   let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
      return;
   };
   let text = STATE.with_borrow(|state| logic::edited(&state.edits, channel, id).map(str::to_owned));
   if let Some(text) = text {
      let _ = message.set_content(&text);
   }
}

/// Redraws a message from the cache with `text`, when the cache lets us.
async fn redraw(message: u64, text: &str) {
   let Some(found) = find_message(message).await else {
      return;
   };
   if found.set_content(text).is_ok() {
      let _ = enqueue_update(&found);
   } else {
      write(Level::Info, "local-message-edit: the cached message refused a local change");
   }
}

fn place_rows(options: &Options) {
   let mut rows = Vec::new();
   let mut row = |tag: u32, label: &str, shown: bool| {
      if !shown {
         return;
      }
      let action = MessageAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_message_action(tag, &action) {
         Ok(placed) => rows.push(placed),
         Err(err) => write(Level::Info, &format!("local-message-edit: no message row: {}", err.name())),
      }
   };
   row(ROW_EDIT, "Edit Message (Local Demo)", options.edit_row);
   row(ROW_AGAIN, "Edit Again (Local Demo)", options.edit_row);
   row(ROW_DELETE, "Delete locally", options.delete_row);
   row(ROW_RESTORE, "Restore Original Message", options.restore_row);
   STATE.with_borrow_mut(|state| state.rows = rows);
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }),
   )
}

fn open_editor(channel: u64, message: u64, current: String, original: String) {
   let built = (|| -> Result<(Node, Node), UiError> {
      let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }))?;
      let entry = Node::create(
         ENTRY,
         &Component::Input(Input {
            initial:     current.clone(),
            placeholder: "Enter new message content...".to_owned(),
            style:       InputStyle::Plain,
            multiline:   true,
         }),
      )?;
      root.insert(&entry, None);
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
      footer.insert(&button(SAVE, "Save Local Edit", ButtonStyle::Primary)?, None);
      Ok((root, footer))
   })();
   let opened = built.and_then(|(root, footer)| {
      let dialog = Dialog {
         title:    "Edit Message (Local Demo)".to_owned(),
         subtitle: Some("This only changes the message on your screen. Nobody else sees it.".to_owned()),
         size:     DialogSize::Small,
      };
      open_dialog(&dialog, &root, Some(&footer))
   });
   match opened {
      Ok(mounted) => STATE.with_borrow_mut(|state| {
         state.editing = Some(Editing { channel, message, typed: current, original, _dialog: Some(mounted) });
      }),
      Err(err) => toast(&format!("Local Message Edit: could not open ({})", err.name())),
   }
}

async fn finish(name: Option<String>) {
   let Some(editing) = STATE.with_borrow_mut(|state| state.editing.take()) else {
      return;
   };
   let Some(text) = name else { return };
   STATE.with_borrow_mut(|state| {
      logic::put(
         &mut state.edits,
         Edit {
            channel: editing.channel,
            message: editing.message,
            original: editing.original.clone(),
            edited: text.clone(),
         },
      );
   });
   redraw(editing.message, &text).await;
}

async fn delete_locally(channel: u64, message: u64) {
   match hide_message(channel, message).await {
      Ok(kept) => {
         STATE.with_borrow_mut(|state| state.hidden.push((format!("{}:{}", channel, message), kept)));
      },
      Err(err) => toast(&format!("Could not hide it: {err}")),
   }
}

async fn restore(channel: u64, message: u64) {
   let taken = STATE.with_borrow_mut(|state| {
      state.hidden.retain(|(held, _)| held != &format!("{channel}:{message}"));
      logic::take(&mut state.edits, channel, message)
   });
   if let Some(edit) = taken {
      redraw(message, &edit.original).await;
   }
}

struct LocalMessageEdit;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_write],
   enabled: false,
   warning: "Changes how messages look on your screen only, which can mislead screenshots",
   description: "Edit or delete any message on your screen only, like a modified-client demo",
   version: "0.2.0",
   author: "HaloCord (from TestCord's LocalMessageEditor)",
)]
impl Plugin for LocalMessageEdit {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         intercept(TAG_CREATE, Event::MessageCreate.name(), all).map_err(gateway)?,
         intercept(TAG_UPDATE, Event::MessageUpdate.name(), all).map_err(gateway)?,
      ];
      let route = |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let replies = vec![
         intercept_responses(TAG_HISTORY, &route(Some(Method::Get), Api::Messages)),
         intercept_responses(TAG_PINS, &route(Some(Method::Get), Api::Pins)),
         intercept_responses(TAG_SEARCH, &route(None, Api::Search)),
      ];
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.replies = replies;
      });
      place_rows(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      place_rows(&options);
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return false;
      };
      match tag {
         ROW_RESTORE => STATE.with_borrow(|state| {
            logic::edited(&state.edits, channel, id).is_some()
               || state.hidden.iter().any(|(held, _)| held == &format!("{channel}:{id}"))
         }),
         ROW_EDIT => STATE.with_borrow(|state| logic::edited(&state.edits, channel, id).is_none()),
         ROW_AGAIN => STATE.with_borrow(|state| logic::edited(&state.edits, channel, id).is_some()),
         ROW_DELETE => true,
         _ => false,
      }
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         toast("This message has no id to change");
         return;
      };
      match tag {
         ROW_EDIT | ROW_AGAIN => {
            let plain = message.content().unwrap_or_default();
            let (current, original) = STATE.with_borrow(|state| {
               logic::edited(&state.edits, channel, id).map_or_else(
                  || (plain.clone(), plain.clone()),
                  |edited| {
                     let original = state
                        .edits
                        .iter()
                        .find(|edit| edit.is(channel, id))
                        .map(|edit| edit.original.clone())
                        .unwrap_or_else(|| plain.clone());
                     (edited.to_owned(), original)
                  },
               )
            });
            open_editor(channel, id, current, original);
         },
         ROW_DELETE => delete_locally(channel, id).await,
         ROW_RESTORE => restore(channel, id).await,
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (ENTRY, ui_handler::Event::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(editing) = &mut state.editing {
               editing.typed = text;
            }
         }),
         (ENTRY, ui_handler::Event::Submit(text)) => finish(Some(text)).await,
         (SAVE, ui_handler::Event::Press) => {
            let typed = STATE.with_borrow(|state| state.editing.as_ref().map(|editing| editing.typed.clone()));
            finish(typed).await;
         },
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => finish(None).await,
         _ => {},
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(message) = payload.message() {
         apply(&message);
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            apply(&message);
         }
      }
      None
   }
}
