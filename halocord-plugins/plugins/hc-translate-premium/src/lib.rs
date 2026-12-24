//! Translate Premium (TestCord's TranslatePremium): the messages of the people you pick turn into
//! your language where they stand, on your screen only.

#[path = "../../shared/cache.rs"]
mod cache;
mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   entities::Message,
   json::Value as Json,
   log::{
      Level,
      write,
   },
   rewrite::enqueue_update,
   settings::{
      self,
      Choice as SettingChoice,
      Kind,
      Select,
      Spec,
      SwitchSpec,
   },
   storage,
   stores::find_message,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      MessageAction,
      add_menu_action,
      add_message_action,
      toast,
   },
};
use sunbird_sdk::Event;

const ADD: u32 = 0;
const STOP: u32 = 1;
const VIEW: u32 = 2;

const CREATED: u32 = 0;
const UPDATED: u32 = 1;
const DELETED: u32 = 2;

const TARGET: &str = "targetLanguage";
const SKIP: &str = "skipLanguage";
const TRACKED: &str = "trackedUsers";
const TOAST: &str = "toast";
/// Where 0.1.0 kept the people picked from the menu.
const OLD_TRACKED: &str = "tracked";
const MAX_ORIGINALS: usize = 1000;
/// Discord may still be storing a message when its translation is back.
const RETRY_MS: u32 = 500;

#[derive(Default)]
struct State {
   add:       Option<Action>,
   _rows:     Vec<Action>,
   _events:   Vec<Subscription>,
   /// What each translated message said, oldest first.
   originals: Vec<(u64, String)>,
   /// The newest translation asked for per message, so a slow answer never
   /// covers a later edit.
   asked:     HashMap<u64, u64>,
   turn:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn spec(key: &str, title: &str, description: &str, kind: Kind) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   }
}

fn languages() -> Kind {
   let options = logic::LANGUAGES
      .iter()
      .map(|(code, name)| {
         SettingChoice {
            value: (*code).to_owned(),
            label: (*name).to_owned(),
         }
      })
      .collect();
   Kind::Select(Select {
      options,
      default: "en".to_owned(),
   })
}

fn define() {
   settings::define(&[
      spec(
         "targetLanguage",
         "Target language",
         "Translate messages to this language",
         languages(),
      ),
      spec(
         "skipLanguage",
         "Skip language",
         "Do not translate if the message is already in this language",
         languages(),
      ),
      spec(
         "trackedUsers",
         "Tracked users",
         "Comma-separated user IDs to auto-translate (managed by right-clicking a person)",
         Kind::Text(String::new()),
      ),
      spec(
         "toast",
         "Say when the list changes",
         "Show a short note when someone is added or taken off",
         Kind::Switch(SwitchSpec {
            default: true,
            holds:   None,
         }),
      ),
   ]);
}

fn written(key: &str) -> String {
   match settings::get(key) {
      settings::Value::Text(text) => text,
      _ => String::new(),
   }
}

fn target() -> String {
   logic::target_or_default(&written(TARGET))
}

fn is_tracked(user: u64) -> bool {
   logic::tracked(&written(TRACKED)).contains(&user)
}

/// Moves the people 0.1.0 kept in storage into the setting, once.
fn move_old_list() {
   let Some(older) = storage::get(OLD_TRACKED) else {
      return;
   };
   let older = Json::parse(&older)
      .and_then(|value| value.text())
      .unwrap_or_default();
   let list = logic::joined(&written(TRACKED), &older);
   if settings::set(TRACKED, &settings::Value::Text(list)) {
      storage::delete(OLD_TRACKED);
   }
}

fn user_row(tag: u32, label: String) -> Result<Action, String> {
   let row = MenuAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   add_menu_action(tag, MenuTarget::User, &row).map_err(|err| format!("menu row: {}", err.name()))
}

/// The row names the language, so it is made again when that changes.
fn add_row() -> Result<(), String> {
   let label = format!("Auto-Translate to {}", logic::language(&target()));
   // The old row goes first, so there are never two.
   STATE.with_borrow_mut(|state| state.add = None);
   let row = user_row(ADD, label)?;
   STATE.with_borrow_mut(|state| state.add = Some(row));
   Ok(())
}

/// The translation and the language Google detected.
async fn google(text: &str, target: &str) -> Result<(String, String), String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::google_url(target, text),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("Google answered {}", response.status));
   }
   let json = Json::parse(&String::from_utf8_lossy(&response.body)).ok_or("no JSON answer")?;
   let parts = json.items();
   let translated: String = parts
      .first()
      .map(Json::items)
      .unwrap_or_default()
      .iter()
      .filter_map(|piece| piece.items().first()?.text())
      .collect();
   let from = parts.get(2).and_then(Json::text).unwrap_or_default();
   Ok((translated, from))
}

fn put(message: &Message, text: &str) -> bool {
   message.set_content(text).is_ok() && enqueue_update(message).is_ok()
}

/// Shows `text` as the message, on this screen only.
async fn redraw(id: u64, text: &str) {
   if let Some(message) = find_message(id).await
      && put(&message, text)
   {
      return;
   }
   sleep(RETRY_MS).await;
   if let Some(message) = find_message(id).await {
      put(&message, text);
   }
}

fn forget(id: u64) {
   STATE.with_borrow_mut(|state| {
      state.originals.retain(|(known, _)| *known != id);
      state.asked.remove(&id);
   });
}

async fn translate(id: u64, content: String) {
   let turn = STATE.with_borrow_mut(|state| {
      if state.originals.iter().any(|(known, _)| *known == id) {
         return None;
      }
      state.turn += 1;
      state.asked.insert(id, state.turn);
      Some(state.turn)
   });
   let Some(turn) = turn else { return };
   let answer = google(&content, &target()).await;
   let newest = STATE.with_borrow_mut(|state| {
      let newest = state.asked.get(&id) == Some(&turn);
      if newest {
         state.asked.remove(&id);
      }
      newest
   });
   if !newest {
      return;
   }
   let (text, from) = match answer {
      Ok(answer) => answer,
      Err(err) => {
         write(Level::Warn, &format!("a message was not translated: {err}"));
         return;
      },
   };
   if text.is_empty() || from == logic::target_or_default(&written(SKIP)) {
      return;
   }
   STATE.with_borrow_mut(|state| {
      if state.originals.len() >= MAX_ORIGINALS {
         state.originals.remove(0);
      }
      state.originals.push((id, content));
   });
   redraw(id, &text).await;
}

struct TranslatePremium;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway, http, rewrite],
   description: "Translates every message from the people you pick, right where it stands",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TranslatePremium {
   async fn init() -> Result<(), String> {
      define();
      move_old_list();
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let events = vec![
         subscribe(CREATED, Event::MessageCreate.name(), all())?,
         subscribe(UPDATED, Event::MessageUpdate.name(), all())?,
         subscribe(DELETED, Event::MessageDelete.name(), all())?,
      ];
      add_row()?;
      let view = MessageAction {
         row:         Choice {
            label:  "View Original Message".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let view =
         add_message_action(VIEW, &view).map_err(|err| format!("message row: {}", err.name()))?;
      let stop = user_row(STOP, "Stop Auto-Translating".to_owned())?;
      STATE.with_borrow_mut(|state| {
         state._rows = vec![view, stop];
         state._events = events;
      });
      Ok(())
   }

   async fn setting_changed(key: String, _value: settings::Value) {
      if key == TARGET
         && let Err(err) = add_row()
      {
         write(Level::Warn, &err);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      if tag == DELETED {
         if let Some(id) = payload.id() {
            forget(id);
         }
         return;
      }
      let Some(id) = payload.id() else { return };
      if tag == UPDATED {
         forget(id);
      }
      let Some(author) = payload.author() else {
         return;
      };
      if !is_tracked(author) {
         return;
      }
      let content = payload.content().unwrap_or_default();
      if !content.is_empty() {
         translate(id, content).await;
      }
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      current_user() != Some(id) && is_tracked(id) == (tag == STOP)
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let (list, now_in) = logic::toggle(&written(TRACKED), id);
      if !settings::set(TRACKED, &settings::Value::Text(list)) {
         toast("Couldn't save the list");
         return;
      }
      if matches!(settings::get(TOAST), settings::Value::Switch(false)) {
         return;
      }
      let name = cache::username(id).await;
      if now_in {
         let language = target();
         toast(&format!("Now auto-translating {name} to {}", logic::language(&language)));
      } else {
         toast(&format!("Stopped translating {name}"));
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message.id().is_some_and(|id| {
         STATE.with_borrow(|state| state.originals.iter().any(|(known, _)| *known == id))
      })
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else { return };
      let original = STATE.with_borrow(|state| {
         let found = state.originals.iter().find(|(known, _)| *known == id);
         found.map(|(_, text)| text.clone())
      });
      if let Some(original) = original {
         toast(&format!("Original: {original}"));
      }
   }
}
