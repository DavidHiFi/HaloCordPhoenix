//! Anti Rickroll (Vencord's AntiRickroll idea): a warning line under any
//! message whose links are known rickrolls, or match your own list. Message
//! text is learned the way Message Colors learns it: gateway events, loaded
//! history and one bounded cache read at start.
mod logic;

use std::collections::{
   HashMap,
   VecDeque,
};

use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      observe,
   },
   entities::Body,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "customLinks",
      title = "Your rickroll links",
      description = "Links to warn about too, split by commas. A link warns when the address contains one of these",
      default = ""
   )]
   custom_links: String,
   #[setting(
      key = "customVideoIds",
      title = "Your rickroll video ids",
      description = "YouTube video ids to warn about too, split by commas",
      default = ""
   )]
   custom_videos: String,
}

const RED: u32 = 0xFFED_4245;
/// Texts kept in memory, newest last.
const KEPT: usize = 5000;
const CACHED: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id'), \
                      json_extract(CAST(v AS TEXT), '$.content') FROM messages \
                      WHERE json_extract(CAST(v AS TEXT), '$.content') LIKE '%http%' LIMIT 5000";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// Messages loaded over the API.
   Loaded,
   /// A message sent or edited.
   Changed,
   /// A message deleted.
   Deleted,
   /// The warning line under a message.
   Row,
}

#[derive(Default)]
struct State {
   texts:  HashMap<u64, String>,
   order:  VecDeque<u64>,
   row:    Option<Decorator>,
   hooks:  Vec<Interceptor>,
   subs:   Vec<Subscription>,
}

thread_local! {
   static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         row.invalidate(id);
      }
   });
}

/// Remembers `text` for `id` when it carries a link, and redraws the row
/// either way a link may have come or gone.
fn read(id: u64, text: &str) {
   let changed = STATE.with_borrow_mut(|state| {
      if !text.contains("http") {
         if state.texts.remove(&id).is_none() {
            return false;
         }
         state.order.retain(|kept| *kept != id);
         return true;
      }
      if state.texts.get(&id).is_some_and(|kept| kept == text) {
         return false;
      }
      if state.texts.insert(id, text.to_owned()).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.texts.remove(&old);
            }
         }
      }
      true
   });
   if changed {
      redraw(Some(id));
   }
}

fn forget(id: u64) {
   let gone = STATE.with_borrow_mut(|state| {
      state.order.retain(|kept| *kept != id);
      state.texts.remove(&id).is_some()
   });
   if gone {
      redraw(Some(id));
   }
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

/// Reads link-carrying messages already in the client's cache, so old
/// messages warn too.
async fn seed() {
   let Ok(found) = sql(CACHED.to_owned(), Vec::new()).await else { return };
   for row in &found.rows {
      let id = cell_text(row.first()).and_then(|id| id.parse::<u64>().ok());
      if let (Some(id), Some(text)) = (id, cell_text(row.get(1))) {
         read(id, &text);
      }
   }
}

fn message(json: &Value) -> Option<(u64, String)> {
   let id = json.get("id")?.unsigned()?;
   let text = json.get("content")?.text()?;
   Some((id, text))
}

struct AntiRickroll;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Anti Rickroll: warns under a message when a link is a known rickroll or matches your list",
   version: "0.1.0",
   author: "Halo (from Vencord's AntiRickroll)",
)]
impl Plugin for AntiRickroll {
   async fn init() -> Result<(), String> {
      let get = |endpoint: Api| Route {
         method: Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get(Api::Messages)),
         observe(Hook::Loaded.into(), &get(Api::Message)),
         observe(Hook::Loaded.into(), &get(Api::Pins)),
         observe(Hook::Loaded.into(), &get(Api::Search)),
      ];
      let all = || Filter {
         channel: None,
         guild: None,
         author: None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let subs = vec![
         subscribe(Hook::Changed.into(), Event::MessageCreate.name(), all()).map_err(gateway)?,
         subscribe(Hook::Changed.into(), Event::MessageUpdate.name(), all()).map_err(gateway)?,
         subscribe(Hook::Deleted.into(), Event::MessageDelete.name(), all()).map_err(gateway)?,
      ];
      let row = decorate(Hook::Row.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.row = Some(row);
      });
      seed().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      match key {
         OptionsKey::CustomLinks | OptionsKey::CustomVideos => redraw(None),
      }
   }

   async fn discord_response(_tag: Hook, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      for message in body.messages() {
         if let (Some(id), Some(text)) = (message.id(), message.content()) {
            read(id, &text);
         }
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Changed => {
            if let Some((id, text)) = message(&json) {
               read(id, &text);
            }
         },
         Hook::Deleted => {
            if let Some(id) = json.get("id").and_then(|id| id.unsigned()) {
               forget(id);
            }
         },
         Hook::Loaded | Hook::Row => {},
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let text = STATE.with_borrow(|state| state.texts.get(&id).cloned())?;
      let options = Options::load();
      let hit = logic::warning(
         &text,
         &logic::list(&options.custom_links),
         &logic::list(&options.custom_videos),
      )?;
      Some(Rendered {
         pieces: vec![Piece {
            text: format!("Warning: {}", logic::line(hit)),
            color: Some(RED),
            icons: Vec::new(),
         }],
         tint: None,
      })
   }
}
