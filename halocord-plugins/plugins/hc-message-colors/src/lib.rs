mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use logic::{
   Found,
   Kinds,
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
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showCode",
      title = "Write the code",
      description = "Write each color's code beside its swatch",
      default = true
   )]
   show_code:  bool,
   #[setting(
      key = "colorText",
      title = "Color the code",
      description = "Draw each code in its own color. Off draws it in the usual text color",
      default = true
   )]
   color_text: bool,
   #[setting(
      key = "swatch",
      title = "Show swatches",
      description = "Draw a small square of each color",
      default = true
   )]
   swatch:     bool,
   #[setting(
      key = "enableShortHexCodes",
      title = "Short hex codes",
      description = "Also read three-letter codes like #39f",
      default = true
   )]
   short_hex:  bool,
   #[setting(
      key = "rgb",
      title = "rgb() codes",
      description = "Also read rgb(255, 0, 66) and rgba(...)",
      default = true
   )]
   rgb:        bool,
   #[setting(
      key = "hsl",
      title = "hsl() codes",
      description = "Also read hsl(340, 100%, 50%)",
      default = true
   )]
   hsl:        bool,
   #[setting(
      key = "most",
      title = "Most colors per message",
      description = "Show at most this many colors under one message",
      default = 8.0
   )]
   most:       f64,
}

const SQUARE: &str =
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4"/></svg>"#;
/// Messages with colors kept in memory, newest last.
const KEPT: usize = 5000;
const CACHED: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id'), \
                      json_extract(CAST(v AS TEXT), '$.content') FROM messages \
                      WHERE json_extract(CAST(v AS TEXT), '$.content') LIKE '%#%' \
                      OR json_extract(CAST(v AS TEXT), '$.content') LIKE '%rgb%' \
                      OR json_extract(CAST(v AS TEXT), '$.content') LIKE '%hsl%' LIMIT 5000";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// Messages loaded over the API.
   Loaded,
   /// A message sent or edited.
   Changed,
   /// A message deleted.
   Deleted,
   /// The swatch line under a message.
   Row,
}

#[derive(Default)]
struct State {
   colors: HashMap<u64, Vec<Found>>,
   order:  VecDeque<u64>,
   row:    Option<Decorator>,
   hooks:  Vec<Interceptor>,
   subs:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn kinds(options: &Options) -> Kinds {
   Kinds {
      short_hex: options.short_hex,
      rgb:       options.rgb,
      hsl:       options.hsl,
   }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn most(options: &Options) -> usize {
   if options.most.is_finite() { options.most.clamp(1.0, 50.0) as usize } else { 8 }
}

/// Reads the colors in message `id`'s `text` and redraws it when they changed.
fn read(id: u64, text: &str) {
   let options = Options::load();
   let found = logic::find(text, kinds(&options), most(&options));
   let changed = STATE.with_borrow_mut(|state| {
      if found.is_empty() {
         if state.colors.remove(&id).is_none() {
            return false;
         }
         state.order.retain(|kept| *kept != id);
         return true;
      }
      if state.colors.get(&id) == Some(&found) {
         return false;
      }
      if state.colors.insert(id, found).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.colors.remove(&old);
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
      state.colors.remove(&id).is_some()
   });
   if gone {
      redraw(Some(id));
   }
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         row.invalidate(id);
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

/// Reads the colors of messages already in the client's cache, so old messages show them too.
async fn seed() {
   let Ok(found) = sql(CACHED.to_owned(), Vec::new()).await else { return };
   for row in &found.rows {
      let id = cell_text(row.first()).and_then(|id| id.parse::<u64>().ok());
      if let (Some(id), Some(text)) = (id, cell_text(row.get(1))) {
         read(id, &text);
      }
   }
}

/// Clears what was read and reads the cache again, after a setting that changes what counts.
async fn reread() {
   STATE.with_borrow_mut(|state| {
      state.colors.clear();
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

struct MessageColors;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows color codes like #FF0042, rgb() and hsl() in messages as colored swatches under the message",
   version: "0.1.3",
   author: "DavidHiFi",
)]
impl Plugin for MessageColors {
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
         OptionsKey::ShortHex | OptionsKey::Rgb | OptionsKey::Hsl | OptionsKey::Most => {
            reread().await;
         },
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

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let found = STATE.with_borrow(|state| state.colors.get(&id).cloned())?;
      let options = Options::load();
      if !options.swatch && !options.show_code {
         return None;
      }
      let last = found.len().saturating_sub(1);
      let pieces = found
         .into_iter()
         .enumerate()
         .map(|(at, found)| {
            let mut text = String::new();
            if options.show_code {
               text.push_str(&found.text);
            }
            if at < last {
               text.push_str("   ");
            }
            Piece {
               text,
               color: options.color_text.then_some(found.color),
               icons: if options.swatch {
                  vec![Glyph {
                     art:   GlyphArt::Svg(SQUARE.to_owned()),
                     color: Some(found.color),
                     uri:   None,
                  }]
               } else {
                  Vec::new()
               },
            }
         })
         .collect();
      Some(Rendered {
         pieces,
         tint: None,
      })
   }
}
