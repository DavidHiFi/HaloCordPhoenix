mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use logic::Magnet;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      observe,
   },
   entities::{
      Body,
      Message,
   },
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
   types::Icon,
   ui::{
      Action,
      Choice,
      Decorator,
      Glyph,
      GlyphArt,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      copy,
      decorate,
      toast,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "card",
      title = "Show link cards",
      description = "Show each magnet link's file name under the message",
      default = true
   )]
   card:      bool,
   #[setting(
      key = "showSize",
      title = "Show the size",
      description = "Write the download's size beside its name, when the link says it",
      default = true
   )]
   show_size: bool,
   #[setting(
      key = "showHash",
      title = "Show the hash",
      description = "Write the first 8 letters of the torrent's hash beside its name",
      default = false
   )]
   show_hash: bool,
   #[setting(
      key = "most",
      title = "Most links per message",
      description = "Show at most this many magnet links under one message",
      default = 5.0
   )]
   most:      f64,
   #[setting(
      key = "copyRow",
      title = "Copy row",
      description = "Add a \"Copy magnet link\" row to the message menu of messages with magnet links",
      default = true
   )]
   copy_row:  bool,
}

const MAGNET: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 3h5v8a3 3 0 0 0 6 0V3h5v8a8 8 0 0 1-16 0V3zm0 2v2h5V5H4zm11 0v2h5V5h-5z"/></svg>"#;
const COLOR: u32 = 0xff_e0_5d_44;
/// Messages with magnet links kept in memory, newest last.
const KEPT: usize = 5000;
const CACHED: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id'), \
                      json_extract(CAST(v AS TEXT), '$.content') FROM messages \
                      WHERE json_extract(CAST(v AS TEXT), '$.content') LIKE '%magnet:?%' LIMIT 5000";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// Messages loaded over the API.
   Loaded,
   /// A message sent or edited.
   Changed,
   /// A message deleted.
   Deleted,
   /// The card line under a message.
   Card,
   /// The message menu row.
   Copy,
}

#[derive(Default)]
struct State {
   links:  HashMap<u64, Vec<Magnet>>,
   order:  VecDeque<u64>,
   card:   Option<Decorator>,
   action: Option<Action>,
   hooks:  Vec<Interceptor>,
   subs:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn most(options: &Options) -> usize {
   if options.most.is_finite() { options.most.clamp(1.0, 20.0) as usize } else { 5 }
}

/// Reads the magnet links in message `id`'s `text` and redraws it when they changed.
fn read(id: u64, text: &str) {
   let found = logic::find(text, most(&Options::load()));
   let changed = STATE.with_borrow_mut(|state| {
      if found.is_empty() {
         if state.links.remove(&id).is_none() {
            return false;
         }
         state.order.retain(|kept| *kept != id);
         return true;
      }
      if state.links.get(&id) == Some(&found) {
         return false;
      }
      if state.links.insert(id, found).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.links.remove(&old);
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
      state.links.remove(&id).is_some()
   });
   if gone {
      redraw(Some(id));
   }
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(card) = &state.card {
         card.invalidate(id);
      }
   });
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

/// Reads the links in messages already in the client's cache, so old messages show them too.
async fn seed() {
   let Ok(found) = sql(CACHED.to_owned(), Vec::new()).await else { return };
   for row in &found.rows {
      let id = cell_text(row.first()).and_then(|id| id.parse::<u64>().ok());
      if let (Some(id), Some(text)) = (id, cell_text(row.get(1))) {
         read(id, &text);
      }
   }
}

/// Clears what was read and reads the cache again, after the limit changes.
async fn reread() {
   STATE.with_borrow_mut(|state| {
      state.links.clear();
      state.order.clear();
   });
   redraw(None);
   seed().await;
}

fn message(json: &Value) -> Option<(u64, String)> {
   let id = json.get("id")?.unsigned()?;
   let text = json.get("content")?.text()?;
   Some((id, text))
}

/// Adds or removes the menu row to match the setting.
fn set_row(on: bool) {
   let old = STATE.with_borrow_mut(|state| state.action.take());
   drop(old);
   if !on {
      return;
   }
   let added = add_message_action(Hook::Copy.into(), &MessageAction {
      row:         Choice {
         label:  "Copy magnet link".to_owned(),
         icon:   Some(Icon::Svg(MAGNET.to_owned())),
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   });
   match added {
      Ok(action) => STATE.with_borrow_mut(|state| state.action = Some(action)),
      Err(err) => toast(&format!("Rich Magnet Links: could not add the menu row ({})", err.name())),
   }
}

struct RichMagnetLinks;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows the file name and size of magnet links under the message, with a row to copy them",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for RichMagnetLinks {
   async fn init() -> Result<(), String> {
      let get = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Messages)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Message)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Pins)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Search)),
      ];
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let subs = vec![
         subscribe(Hook::Changed.into(), "MESSAGE_CREATE", all()).map_err(gateway)?,
         subscribe(Hook::Changed.into(), "MESSAGE_UPDATE", all()).map_err(gateway)?,
         subscribe(Hook::Deleted.into(), "MESSAGE_DELETE", all()).map_err(gateway)?,
      ];
      let card = decorate(Hook::Card.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.card = Some(card);
      });
      set_row(Options::load().copy_row);
      seed().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Most => reread().await,
         OptionsKey::CopyRow => set_row(settings.copy_row),
         _ => redraw(None),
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
         _ => {},
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message.content().is_some_and(|content| !logic::find(&content, 1).is_empty())
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let found = message.content().map(|content| logic::find(&content, 20)).unwrap_or_default();
      if found.is_empty() {
         toast("Rich Magnet Links: this message has no magnet link");
         return;
      }
      let links: Vec<&str> = found.iter().map(|magnet| magnet.link.as_str()).collect();
      copy(&links.join("\n"));
      toast(&if links.len() == 1 {
         "Copied the magnet link".to_owned()
      } else {
         format!("Copied {} magnet links", links.len())
      });
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.card {
         return None;
      }
      let found = STATE.with_borrow(|state| state.links.get(&id).cloned())?;
      let last = found.len().saturating_sub(1);
      let pieces = found
         .iter()
         .enumerate()
         .map(|(at, magnet)| {
            let mut text = logic::label(magnet, options.show_size, options.show_hash);
            if at < last {
               text.push_str("   ");
            }
            Piece {
               text,
               color: None,
               icons: vec![Glyph {
                  art:   GlyphArt::Svg(MAGNET.to_owned()),
                  color: Some(COLOR),
                  uri:   None,
               }],
            }
         })
         .collect();
      Some(Rendered {
         pieces,
         tint: None,
      })
   }
}
