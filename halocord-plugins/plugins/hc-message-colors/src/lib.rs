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
   log::{
      Level,
      write,
   },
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
      description = "Draw each code in its own color. Off draws it in the usual text color, with \
                     no swatch",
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
      description = "Show at most this many colors under one message, up to 16",
      default = 8.0
   )]
   most:       f64,
   #[setting(
      key = "blockView",
      title = "Swatch side",
      description = "Where the swatch sits beside the code",
      default = BlockView::Right
   )]
   block_view: BlockView,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum BlockView {
   #[choice(value = "right", label = "Right side")]
   Right,
   #[choice(value = "left", label = "Left side")]
   Left,
   #[choice(value = "both", label = "Both sides")]
   Both,
}

const SQUARE: &str = "\u{25a0}";
/// Messages with colors kept in memory, newest last.
const KEPT: usize = 5000;
const CACHED: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id'), \
                      json_extract(CAST(v AS TEXT), '$.content') FROM messages \
                      WHERE json_extract(CAST(v AS TEXT), '$.content') LIKE '%#%' \
                      OR json_extract(CAST(v AS TEXT), '$.content') LIKE '%rgb%' \
                      OR json_extract(CAST(v AS TEXT), '$.content') LIKE '%hsl%' LIMIT 5000";

/// Messages loaded over the API.
const LOADED: u32 = 1;
/// A message sent or edited.
const CHANGED: u32 = 2;
/// A message deleted.
const DELETED: u32 = 3;
/// The line of a message's first color. The next colors' lines follow it, because the client
/// draws each decoration under a message in one color.
const LINE: u32 = 100;
const LINES_MAX: usize = 16;

#[derive(Default)]
struct State {
   colors: HashMap<u64, Vec<Found>>,
   order:  VecDeque<u64>,
   lines:  Vec<Decorator>,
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
   if options.most.is_finite() { options.most.clamp(1.0, 16.0) as usize } else { 8 }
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
      for line in &state.lines {
         line.invalidate(id);
      }
   });
}

fn place_lines(count: usize) -> Result<(), String> {
   let lines = (LINE..)
      .zip(0..)
      .take(count.min(LINES_MAX))
      .map(|(tag, priority)| decorate(tag, Decoration::MessageContent.name(), priority))
      .collect::<Result<Vec<_>, _>>()
      .map_err(|err| err.name().to_owned())?;
   STATE.with_borrow_mut(|state| state.lines = lines);
   Ok(())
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
   grants: [gateway, discord_read],
   description: "Shows color codes like #FF0042, rgb() and hsl() in messages as colored swatches under the message",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for MessageColors {
   async fn init() -> Result<(), String> {
      let get = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(LOADED, &get(sunbird_sdk::Api::Messages)),
         observe(LOADED, &get(sunbird_sdk::Api::Message)),
         observe(LOADED, &get(sunbird_sdk::Api::Pins)),
         observe(LOADED, &get(sunbird_sdk::Api::Search)),
      ];
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let subs = vec![
         subscribe(CHANGED, "MESSAGE_CREATE", all()).map_err(gateway)?,
         subscribe(CHANGED, "MESSAGE_UPDATE", all()).map_err(gateway)?,
         subscribe(DELETED, "MESSAGE_DELETE", all()).map_err(gateway)?,
      ];
      place_lines(most(&Options::load()))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
      });
      seed().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Most
         && let Err(err) = place_lines(most(&settings))
      {
         write(Level::Warn, &format!("color lines: {err}"));
      }
      match key {
         OptionsKey::ShortHex | OptionsKey::Rgb | OptionsKey::Hsl | OptionsKey::Most => {
            reread().await;
         },
         _ => redraw(None),
      }
   }

   async fn discord_response(_tag: u32, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      for message in body.messages() {
         if let (Some(id), Some(text)) = (message.id(), message.content()) {
            read(id, &text);
         }
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         CHANGED => {
            if let Some((id, text)) = message(&json) {
               read(id, &text);
            }
         },
         DELETED => {
            if let Some(id) = json.get("id").and_then(|id| id.unsigned()) {
               forget(id);
            }
         },
         _ => {},
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      let at = usize::try_from(tag.checked_sub(LINE)?).ok()?;
      let found = STATE.with_borrow(|state| state.colors.get(&id)?.get(at).cloned())?;
      let options = Options::load();
      // Without its code a swatch is all there is, so it keeps its color.
      let colored = options.color_text || !options.show_code;
      let swatch = options.swatch && colored;
      let left = swatch && options.show_code && options.block_view != BlockView::Right;
      let right = swatch && !(options.show_code && options.block_view == BlockView::Left);
      let text = [
         left.then_some(SQUARE),
         options.show_code.then_some(found.text.as_str()),
         right.then_some(SQUARE),
      ]
      .into_iter()
      .flatten()
      .collect::<Vec<_>>()
      .join(" ");
      if text.is_empty() {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: colored.then_some(found.color),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
