//! Hide Attachments: hide one message's media from its menu, for this device only.
//!
//! Ported from Vencord's HideAttachments. Choosing Hide Media on a message saves
//! its id here; new and loaded copies of that message then arrive without their
//! attachments, embeds, stickers (and buttons, while that setting is on), and a
//! "Media Hidden" line is drawn under it. Nothing is sent to Discord.

mod logic;

use std::{
   cell::RefCell,
   collections::HashSet,
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
      get,
   },
   discord_write::intercept_responses,
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      intercept,
      set_raw_json,
   },
   storage,
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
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
      key = "hiddenLabel",
      title = "Hidden label",
      description = "Text drawn under a message whose media you hid. Empty uses \"Media Hidden\"",
      default = "Media Hidden"
   )]
   label:        String,
   #[setting(
      key = "hideButtons",
      title = "Hide buttons too",
      description = "Also hide a hidden message's buttons and panels",
      default = true
   )]
   hide_buttons: bool,
   #[setting(
      key = "maxHidden",
      title = "Most messages kept hidden",
      description = "Oldest hidden messages come back once this many are kept, 100 to 20000",
      default = 5000.0
   )]
   cap:          f64,
}

const KEY: &str = "hiddenIds";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Hide,
   Show,
   MediaLabel,
   MessagesGet,
}

#[derive(Default)]
struct State {
   hidden:    HashSet<u64>,
   order:     Vec<u64>,
   rows:      Vec<Action>,
   decorator: Option<Decorator>,
   hooks:     Vec<Subscription>,
   watchers:  Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn cap(options: &Options) -> usize {
   if options.cap.is_finite() {
      options.cap.clamp(100.0, 20_000.0) as usize
   } else {
      5000
   }
}

fn save() {
   let text = STATE.with_borrow(|state| logic::save_ids(&state.order));
   if storage::set(KEY, &text).is_err() {
      write(Level::Warn, "Hide Attachments: could not save the hidden list");
   }
}

/// Empties one media field. True when it held anything.
fn clear(message: &Value, key: &str) -> bool {
   match message.get(key) {
      Some(field) if field.kind() == Kind::Array && !field.items().is_empty() => message.set(key, "[]"),
      _ => false,
   }
}

/// Drops a message's own media fields, and the media of any forwarded message
/// nested inside it. True when anything changed.
fn strip(message: &Value, hide_buttons: bool) -> bool {
   let mut changed = false;
   for key in ["attachments", "embeds", "sticker_items"] {
      changed |= clear(message, key);
   }
   if hide_buttons {
      changed |= clear(message, "components");
   }
   if let Some(snaps) = message.get("message_snapshots")
      && snaps.kind() == Kind::Array
   {
      let items = snaps.items();
      let mut inner_changed = false;
      for snap in &items {
         if let Some(inner) = snap.get("message") {
            inner_changed |= strip(&inner, hide_buttons);
            if inner_changed {
               snap.set("message", &inner.to_text());
            }
         }
      }
      if inner_changed {
         changed = true;
         let texts: Vec<String> = items.iter().map(Value::to_text).collect();
         message.set("message_snapshots", &format!("[{}]", texts.join(",")));
      }
   }
   changed
}

/// Walks a loaded body, stripping every message whose id is hidden. True when
/// anything changed. Snapshots are stripped with their host message by
/// [`strip`], so the walk only needs top-level messages.
fn walk(value: &Value, hidden: &HashSet<u64>, hide_buttons: bool) -> bool {
   if value.kind() != Kind::Object {
      return false;
   }
   let mut changed = false;
   if let Some(id) = value.get("id").and_then(|id| id.unsigned())
      && hidden.contains(&id)
   {
      changed |= strip(value, hide_buttons);
   }
   for (key, child) in value.entries() {
      let child_changed = walk(&child, hidden, hide_buttons);
      if child_changed {
         changed |= value.set(&key, &child.to_text());
      }
   }
   changed
}

fn array_len(message: &Value, key: &str) -> usize {
   match message.get(key) {
      Some(field) if field.kind() == Kind::Array => field.items().len(),
      _ => 0,
   }
}

/// Whether a message carries anything the rows can hide, counting a forwarded
/// message's media too.
fn message_has_media(message: &Message) -> bool {
   let json = message.json();
   let mut snapshot_media = false;
   if let Some(snaps) = json.get("message_snapshots")
      && snaps.kind() == Kind::Array
   {
      for snap in snaps.items() {
         if let Some(inner) = snap.get("message") {
            snapshot_media |= array_len(&inner, "attachments") > 0
               || array_len(&inner, "embeds") > 0
               || array_len(&inner, "sticker_items") > 0
               || array_len(&inner, "components") > 0;
         }
      }
   }
   logic::has_media(
      array_len(&json, "attachments"),
      array_len(&json, "embeds"),
      array_len(&json, "sticker_items"),
      array_len(&json, "components"),
      snapshot_media,
   )
}

fn is_hidden(id: u64) -> bool {
   STATE.with_borrow(|state| state.hidden.contains(&id))
}

fn toggle(id: u64) {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      logic::toggle(&mut state.order, id, cap(&options));
      state.hidden = state.order.iter().copied().collect();
   });
   save();
}

/// Redraws the message as Discord now has it, stripped when just hidden. The
/// fresh copy comes from Discord; the edit itself never leaves this device.
async fn refresh(channel: u64, id: u64) {
   let path = format!("/channels/{channel}/messages/{id}");
   let Ok(response) = get(path).await else { return };
   if !(200..300).contains(&response.status) {
      return;
   }
   let Some(json) = Value::parse(&response.body) else { return };
   if is_hidden(id) && !strip(&json, Options::load().hide_buttons) {
      return;
   }
   if let Err(err) = enqueue("MESSAGE_UPDATE", &json.to_text()) {
      write(Level::Warn, &format!("Hide Attachments: redraw failed: {err:?}"));
   }
   STATE.with_borrow(|state| {
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(Some(id));
      }
   });
}

fn row(label: &str) -> MessageAction {
   MessageAction {
      row:        Choice {
         label: label.to_owned(),
         icon:  None,
         danger: false,
      },
      priority:   0,
      conditional: true,
      children:   Vec::new(),
   }
}

struct HideAttachments;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [rewrite, discord_write, discord_read],
   description: "Hide one message's pictures, videos and embeds from its menu, just for you",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for HideAttachments {
   async fn init() -> Result<(), String> {
      let loaded = storage::get(KEY).map_or_else(Vec::new, |text| logic::load_ids(&text));
      let hidden: HashSet<u64> = loaded.iter().copied().collect();
      let rows = vec![
         add_message_action(Hook::Hide.into(), &row("Hide Media")).map_err(|err| format!("Hide Media: {}", err.name()))?,
         add_message_action(Hook::Show.into(), &row("Show Media")).map_err(|err| format!("Show Media: {}", err.name()))?,
      ];
      let decorator = decorate(Hook::MediaLabel.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| format!("Media Hidden line: {}", err.name()))?;
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hooks = vec![
         intercept(Hook::MessagesGet.into(), Event::MessageCreate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
         intercept(Hook::MessagesGet.into(), Event::MessageUpdate.name(), all).map_err(|err| format!("{err:?}"))?,
      ];
      let get_route = |endpoint: Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let watchers = vec![
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Messages)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Message)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Search)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Pins)),
      ];
      STATE.with_borrow_mut(|state| {
         state.hidden = hidden;
         state.order = loaded;
         state.rows = rows;
         state.decorator = Some(decorator);
         state.hooks = hooks;
         state.watchers = watchers;
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if key == OptionsKey::Label {
         STATE.with_borrow(|state| {
            if let Some(decorator) = &state.decorator {
               decorator.invalidate(None);
            }
         });
      }
   }

   fn action_visible(tag: Hook, message: &Message) -> bool {
      let Some(id) = message.id() else { return false };
      let hidden = is_hidden(id);
      (tag == Hook::Hide && !hidden || tag == Hook::Show && hidden) && message_has_media(message)
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         return;
      };
      if tag == Hook::Hide && !is_hidden(id) || tag == Hook::Show && is_hidden(id) {
         toggle(id);
         refresh(channel, id).await;
      }
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      let Some(id) = payload.id() else {
         return rewrite_handler::Verdict::Keep;
      };
      if is_hidden(id) {
         let json = payload.json();
         if strip(&json, Options::load().hide_buttons)
            && let Err(err) = set_raw_json(payload, &json.to_text())
         {
            write(Level::Warn, &format!("Hide Attachments: rewriting a message: {err:?}"));
         }
      }
      rewrite_handler::Verdict::Keep
   }

   async fn discord_rewrite_response(
      _tag: Hook,
      _request: Request,
      status: u16,
      body: &sunbird::plugin::entities::Body,
   ) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let hidden = STATE.with_borrow(|state| state.hidden.clone());
      if hidden.is_empty() {
         return None;
      }
      let hide_buttons = Options::load().hide_buttons;
      let root = Value::parse(&body.text()?)?;
      let changed = match root.kind() {
         Kind::Array => {
            let items = root.items();
            let mut any = false;
            let mut texts = Vec::with_capacity(items.len());
            for item in &items {
               any |= walk(item, &hidden, hide_buttons);
               texts.push(item.to_text());
            }
            if any {
               let joined = format!("[{}]", texts.join(","));
               return Some(Response { status, body: joined });
            }
            false
         },
         Kind::Object => walk(&root, &hidden, hide_buttons),
         _ => false,
      };
      changed.then(|| Response {
         status,
         body: root.to_text(),
      })
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      if !is_hidden(id) {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::label(&Options::load().label),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
