mod logic;

use std::cell::RefCell;

use logic::Pinned;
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
   storage,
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
      key = "label",
      title = "Label",
      description = "Text drawn beside the name on a pinned message when the pin is off",
      default = "Pinned"
   )]
   label: String,
   #[setting(
      key = "icon",
      title = "Show the pin",
      description = "Draw a small pin beside the name. Off draws the label instead",
      default = true
   )]
   icon:  bool,
   #[setting(
      key = "color",
      title = "Color",
      description = "Hex colour of the pin and label, like #a6adc8",
      default = "#a6adc8"
   )]
   color: String,
   #[setting(
      key = "remember",
      title = "Remember pins",
      description = "Keep the pinned messages seen so the mark is there after a restart",
      default = true
   )]
   remember: bool,
   #[setting(
      key = "limit",
      title = "Most pins kept",
      description = "How many pinned messages to remember; the oldest go first",
      default = 5000.0
   )]
   limit: f64,
}

const GREY: u32 = 0xFFB5_BAC1;
const PIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 3h8v2l-1 1v5l3 3v2h-5v6l-1 1-1-1v-6H6v-2l3-3V6L8 5z"/></svg>"#;
const SAVED: &str = "pinned";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// A channel's messages, or one message, loaded over the API.
   Loaded,
   /// A channel's pins list.
   Pins,
   /// A message changed, pins included.
   Updated,
   /// A message was deleted.
   Deleted,
   /// The line under a pinned message.
   Row,
}

#[derive(Default)]
struct State {
   pinned: Pinned,
   row:    Option<Decorator>,
   hooks:  Vec<Interceptor>,
   subs:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn limit(options: &Options) -> usize {
   if options.limit.is_finite() && options.limit >= 1.0 {
      options.limit as usize
   } else {
      5000
   }
}

/// Marks or clears each `(id, pinned)` pair, redraws the ones that changed and saves the list.
fn apply(changes: &[(u64, bool)]) {
   let options = Options::load();
   let limit = limit(&options);
   let changed: Vec<u64> = STATE.with_borrow_mut(|state| {
      changes
         .iter()
         .filter(|(id, pinned)| state.pinned.set(*id, *pinned, limit))
         .map(|(id, _)| *id)
         .collect()
   });
   if changed.is_empty() {
      return;
   }
   STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         for id in &changed {
            row.invalidate(Some(*id));
         }
      }
   });
   if options.remember {
      save();
   }
}

fn save() {
   let text = STATE.with_borrow(|state| state.pinned.to_json());
   if let Err(err) = storage::set(SAVED, &text) {
      write(Level::Warn, &format!("could not save pins: {err:?}"));
   }
}

fn pinned(json: &Value) -> Option<(u64, bool)> {
   let id = json.get("id")?.unsigned()?;
   let pinned = json.get("pinned")?.boolean()?;
   Some((id, pinned))
}

fn redraw_all() {
   STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         row.invalidate(None);
      }
   });
}

struct PinIcon;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Marks pinned messages with a pin under their text. Only watches; it never pins or sends anything",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for PinIcon {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      if options.remember
         && let Some(text) = storage::get(SAVED)
      {
         let mut saved = Pinned::parse(&text);
         saved.trim(limit(&options));
         STATE.with_borrow_mut(|state| state.pinned = saved);
      }
      let get = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Messages)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Message)),
         observe(Hook::Pins.into(), &get(sunbird_sdk::Api::Pins)),
      ];
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let subs = vec![
         subscribe(Hook::Updated.into(), "MESSAGE_CREATE", all()).map_err(gateway)?,
         subscribe(Hook::Updated.into(), "MESSAGE_UPDATE", all()).map_err(gateway)?,
         subscribe(Hook::Deleted.into(), "MESSAGE_DELETE", all()).map_err(gateway)?,
      ];
      let row = decorate(Hook::Row.into(), Decoration::MessageHeader.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.row = Some(row);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Remember => {
            if settings.remember {
               save();
            } else {
               storage::delete(SAVED);
            }
         },
         OptionsKey::Limit => {
            let limit = limit(&settings);
            STATE.with_borrow_mut(|state| state.pinned.trim(limit));
            if settings.remember {
               save();
            }
         },
         _ => {},
      }
      redraw_all();
   }

   async fn discord_response(tag: Hook, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      let changes: Vec<(u64, bool)> = body
         .messages()
         .iter()
         .filter_map(|message| match tag {
            Hook::Pins => Some((message.id()?, true)),
            _ => pinned(&message.json()),
         })
         .collect();
      apply(&changes);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Updated => {
            if let Some(change) = pinned(&json) {
               apply(&[change]);
            }
         },
         Hook::Deleted => {
            if let Some(id) = json.get("id").and_then(|id| id.unsigned()) {
               apply(&[(id, false)]);
            }
         },
         _ => {},
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      if !STATE.with_borrow(|state| state.pinned.contains(id)) {
         return None;
      }
      let options = Options::load();
      let color = logic::color(&options.color).unwrap_or(GREY);
      let text = options.label.trim().to_owned();
      let icons = if options.icon {
         vec![Glyph {
            art:   GlyphArt::Svg(PIN.to_owned()),
            color: Some(color),
            uri:   None,
         }]
      } else {
         Vec::new()
      };
      if text.is_empty() && icons.is_empty() {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: Some(color),
            icons,
         }],
         tint:   None,
      })
   }
}
