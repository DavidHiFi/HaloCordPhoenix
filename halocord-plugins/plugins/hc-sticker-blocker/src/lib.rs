//! Sticker Blocker (Equicord's StickerBlocker): hides the stickers you block,
//! on this device only.
//!
//! The original draws a cat gif, a message and an Unblock button where the
//! sticker was. Discord Phoenix gives plugins no way to draw in place of a
//! sticker, so the sticker is taken out of the message as it arrives and the
//! gif goes in as a picture under it. The message is a line below, and Unblock
//! is a row on the message's menu. Nothing is sent to Discord.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use hcs_logic::json;
use logic::Sticker;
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
      GatewayError,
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
   settings::{
      self,
      Kind as SettingKind,
      Spec,
      SwitchSpec,
   },
   storage,
   stores::find_message,
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
};

const LIVE: u32 = 1;
const HISTORY: u32 = 2;
const PLACEHOLDER: u32 = 3;
const DETAILS: u32 = 4;
/// Menu rows, one for each of the stickers a message can hold.
const BLOCK: u32 = 10;
const UNBLOCK: u32 = 20;
const ROWS: u32 = 3;

/// Discord's number for a Lottie sticker, which the original can't block.
const LOTTIE: u64 = 3;
/// How many messages with a hidden sticker are remembered.
const REMEMBERED: usize = 1000;
const GIF: &str = "https://equicord.org/assets/plugins/stickerBlocker/blocked.gif";
const GIF_SIZE: u32 = 160;

const BLOCKED: &str = "blockedStickers";
const SHOW_GIF: &str = "showGif";
const SHOW_MESSAGE: &str = "showMessage";
const SHOW_BUTTON: &str = "showButton";
const SHOW_PLACEHOLDER: &str = "showPlaceholder";
const PLACEHOLDER_TEXT: &str = "placeholder";
const BLOCK_LABEL: &str = "blockLabel";
const UNBLOCK_LABEL: &str = "unblockLabel";
const CLEAR: &str = "clear";
/// The names of the blocked stickers, and the whole list before 0.2.0.
const NAMES: &str = "blocked";

/// A sticker taken out of a message, with the JSON that puts it back.
#[derive(Clone)]
struct Item {
   sticker: Sticker,
   lottie:  bool,
   json:    String,
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   replies: Vec<Interceptor>,
   lines:   Vec<Decorator>,
   rows:    Vec<Action>,
   blocked: Vec<u64>,
   names:   HashMap<u64, String>,
   /// Every sticker of the messages that lost one.
   hidden:  HashMap<u64, Vec<Item>>,
   order:   VecDeque<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

// ---- settings
// ---------------------------------------------------------------------------------

fn define() {
   let spec = |key: &str, title: &str, description: &str, kind: SettingKind| {
      Spec {
         key: key.to_owned(),
         title: title.to_owned(),
         description: Some(description.to_owned()),
         kind,
      }
   };
   let on = |default| {
      SettingKind::Switch(SwitchSpec {
         default,
         holds: None,
      })
   };
   settings::define(&[
      spec(
         SHOW_GIF,
         "Show the cat gif",
         "Whether to show a snazzy cat gif",
         on(true),
      ),
      spec(
         SHOW_MESSAGE,
         "Show a message",
         "Whether to show a message detailing which id was blocked",
         on(false),
      ),
      spec(
         SHOW_BUTTON,
         "Show an Unblock row",
         "Whether to show a row to unblock the sticker, on the message's menu",
         on(true),
      ),
      spec(
         BLOCKED,
         "Blocked stickers",
         "The list of blocked sticker IDs (don't edit unless you know what you're doing)",
         SettingKind::Text(String::new()),
      ),
      spec(
         SHOW_PLACEHOLDER,
         "Show a placeholder",
         "Show a line where a blocked sticker was",
         on(true),
      ),
      spec(
         PLACEHOLDER_TEXT,
         "Placeholder text",
         "What the placeholder line says",
         SettingKind::Text("Blocked sticker".to_owned()),
      ),
      spec(
         BLOCK_LABEL,
         "Block row name",
         "What the row that blocks a sticker says",
         SettingKind::Text("Block Sticker".to_owned()),
      ),
      spec(
         UNBLOCK_LABEL,
         "Unblock row name",
         "What the row that unblocks a sticker says",
         SettingKind::Text("Unblock Sticker".to_owned()),
      ),
      spec(
         CLEAR,
         "Unblock every sticker",
         "Empty the list of blocked stickers",
         SettingKind::Button(None),
      ),
   ]);
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn written(key: &str) -> String {
   match settings::get(key) {
      settings::Value::Text(text) => text,
      _ => String::new(),
   }
}

// ---- the block list
// ---------------------------------------------------------------------------------

/// Reads the list. Before 0.2.0 it was only in the plugin's storage.
fn load() {
   let mut ids = logic::ids(&written(BLOCKED));
   let mut names = HashMap::new();
   let stored = storage::get(NAMES).and_then(|stored| Value::parse(&stored));
   for item in stored.iter().flat_map(Value::items) {
      if let Some(id) = item.get("id").and_then(|id| id.unsigned()) {
         let name = item.get("name").and_then(|name| name.text());
         names.insert(id, name.unwrap_or_default());
      }
   }
   if ids.is_empty() && !names.is_empty() {
      ids = names.keys().copied().collect();
      ids.sort_unstable();
   }
   STATE.with_borrow_mut(|state| {
      state.blocked = ids;
      state.names = names;
   });
   save();
}

fn save() {
   let (list, names) = STATE.with_borrow_mut(|state| {
      let State { blocked, names, .. } = state;
      names.retain(|id, _| blocked.contains(id));
      let stored = json::array(blocked.iter().map(|id| {
         json::object([
            ("id", json::string(&id.to_string())),
            ("name", json::string(names.get(id).map_or("", String::as_str))),
         ])
      }));
      (logic::joined(blocked), stored)
   });
   if written(BLOCKED) != list {
      settings::set(BLOCKED, &settings::Value::Text(list));
   }
   if let Err(err) = storage::set(NAMES, &names) {
      write(Level::Warn, &format!("sticker-blocker: names not saved: {err:?}"));
   }
}

fn is_blocked(id: u64) -> bool {
   STATE.with_borrow(|state| state.blocked.contains(&id))
}

// ---- taking stickers out
// ---------------------------------------------------------------------------------

fn items(message: &Value) -> Option<Vec<Item>> {
   let list = message.get("sticker_items")?;
   Some(
      list
         .items()
         .iter()
         .filter_map(|item| {
            Some(Item {
               sticker: Sticker {
                  id:   item.get("id")?.unsigned()?,
                  name: item.get("name").and_then(|name| name.text()).unwrap_or_default(),
               },
               lottie:  item.get("format_type").and_then(|kind| kind.unsigned()) == Some(LOTTIE),
               json:    item.to_text(),
            })
         })
         .collect(),
   )
}

fn gone(item: &Item) -> bool {
   !item.lottie && is_blocked(item.sticker.id)
}

fn remember(id: u64, items: Vec<Item>) {
   STATE.with_borrow_mut(|state| {
      if state.hidden.insert(id, items).is_none() {
         state.order.push_back(id);
      }
      while state.order.len() > REMEMBERED {
         if let Some(old) = state.order.pop_front() {
            state.hidden.remove(&old);
         }
      }
   });
}

/// The blocked stickers message `id` had.
fn hidden(id: u64) -> Vec<Sticker> {
   let items = STATE.with_borrow(|state| state.hidden.get(&id).cloned());
   items
      .unwrap_or_default()
      .into_iter()
      .filter(gone)
      .map(|item| item.sticker)
      .collect()
}

fn is_gif(embed: &Value) -> bool {
   embed.get("url").and_then(|url| url.text()).as_deref() == Some(GIF)
}

/// The message's embeds, with or without the cat gif at the end.
fn embeds(message: &Value, gif: bool) -> String {
   let mut list: Vec<String> = message
      .get("embeds")
      .iter()
      .flat_map(Value::items)
      .filter(|embed| !is_gif(embed))
      .map(|embed| embed.to_text())
      .collect();
   if gif {
      let size = GIF_SIZE.to_string();
      let picture = json::object([
         ("url", json::string(GIF)),
         ("proxy_url", json::string(GIF)),
         ("width", size.clone()),
         ("height", size),
      ]);
      list.push(json::object([
         ("type", json::string("image")),
         ("url", json::string(GIF)),
         ("thumbnail", picture),
      ]));
   }
   json::array(list)
}

/// The message without its blocked stickers, or `None` when it has none.
fn stripped(message: &Value) -> Option<Value> {
   let id = message.get("id")?.unsigned()?;
   let copy = || Value::parse(&message.to_text());
   let Some(items) = items(message) else {
      // An edit that brings only new embeds would take the gif away.
      if message.get("embeds").is_none() || hidden(id).is_empty() || !switch(SHOW_GIF, true) {
         return None;
      }
      let copy = copy()?;
      copy.set("embeds", &embeds(message, true));
      return Some(copy);
   };
   if !items.iter().any(gone) {
      return None;
   }
   let copy = copy()?;
   let kept = items.iter().filter(|item| !gone(item)).map(|item| item.json.clone());
   copy.set("sticker_items", &json::array(kept));
   copy.remove("stickers");
   copy.set("embeds", &embeds(message, switch(SHOW_GIF, true)));
   remember(id, items);
   Some(copy)
}

/// `value` with the blocked stickers out of every message in it, or `None` when
/// nothing changed. Covers one message, a list, pins and search results.
fn cleaned(value: &Value) -> Option<String> {
   match value.kind() {
      Kind::Array => {
         let mut changed = false;
         let list: Vec<String> = value
            .items()
            .iter()
            .map(|item| {
               cleaned(item).map_or_else(
                  || item.to_text(),
                  |new| {
                     changed = true;
                     new
                  },
               )
            })
            .collect();
         changed.then(|| json::array(list))
      },
      Kind::Object => {
         let mut copy = stripped(value);
         for key in ["referenced_message", "message", "messages", "items", "tabs"] {
            let Some(new) = value.get(key).and_then(|inner| cleaned(&inner)) else {
               continue;
            };
            if copy.is_none() {
               copy = Value::parse(&value.to_text());
            }
            if let Some(copy) = &copy {
               copy.set(key, &new);
            }
         }
         copy.map(|copy| copy.to_text())
      },
      _ => None,
   }
}

// ---- showing it
// ---------------------------------------------------------------------------------

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      for line in &state.lines {
         line.invalidate(id);
      }
   });
}

/// Draws a message again with the list as it is now.
fn show(message: &Value) {
   let Some(id) = message.get("id").and_then(|id| id.unsigned()) else {
      return;
   };
   let Some(copy) = Value::parse(&message.to_text()) else {
      return;
   };
   let items = STATE.with_borrow(|state| state.hidden.get(&id).cloned());
   if let Some(items) = items {
      copy.set("sticker_items", &json::array(items.into_iter().map(|item| item.json)));
      copy.set("embeds", &embeds(message, false));
   }
   let text = cleaned(&copy).unwrap_or_else(|| copy.to_text());
   if let Err(err) = enqueue(Event::MessageUpdate.name(), &text) {
      write(Level::Warn, &format!("sticker-blocker: message not redrawn: {}", err.name()));
      toast("Sticker Blocker: this shows once the channel reloads");
   }
   redraw(Some(id));
}

/// Draws every message that lost a sticker again.
async fn show_hidden() {
   let known = STATE.with_borrow(|state| state.order.iter().copied().collect::<Vec<_>>());
   for id in known {
      if let Some(message) = find_message(id).await {
         show(&message.json());
      }
   }
   redraw(None);
}

fn set_blocked(sticker: &Sticker, blocked: bool) {
   STATE.with_borrow_mut(|state| {
      state.blocked = logic::with(std::mem::take(&mut state.blocked), sticker.id, blocked);
      state.names.insert(sticker.id, sticker.name.clone());
   });
   save();
}

fn place_rows() {
   let block = written(BLOCK_LABEL);
   let unblock = written(UNBLOCK_LABEL);
   let mut rows = Vec::new();
   for index in 0..ROWS {
      for (tag, label) in [
         (BLOCK + index, logic::label(&block, "Block Sticker", index)),
         (UNBLOCK + index, logic::label(&unblock, "Unblock Sticker", index)),
      ] {
         let action = MessageAction {
            row:         Choice {
               label,
               icon: None,
               danger: false,
            },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         match add_message_action(tag, &action) {
            Ok(row) => rows.push(row),
            Err(err) => {
               write(Level::Warn, &format!("sticker-blocker: no menu row: {}", err.name()));
            },
         }
      }
   }
   STATE.with_borrow_mut(|state| state.rows = rows);
}

/// The sticker a menu row is for, and whether the row blocks it.
fn picked(tag: u32, message: &Message) -> Option<(Sticker, bool)> {
   if tag >= UNBLOCK {
      if !switch(SHOW_BUTTON, true) {
         return None;
      }
      let sticker = hidden(message.id()?).into_iter().nth((tag - UNBLOCK) as usize)?;
      return Some((sticker, false));
   }
   let sticker = items(&message.json())?
      .into_iter()
      .filter(|item| !item.lottie && !gone(item))
      .nth(tag.checked_sub(BLOCK)? as usize)?
      .sticker;
   Some((sticker, true))
}

struct StickerBlocker;

#[sunbird_sdk::plugin(
   grants: [gateway, rewrite, discord_write],
   description: "Allows you to block stickers from being displayed",
   version: "0.2.0",
   author: "HaloCord (from Equicord's StickerBlocker by Samwich)",
)]
impl Plugin for StickerBlocker {
   async fn init() -> Result<(), String> {
      define();
      load();
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let refused = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         intercept(LIVE, Event::MessageCreate.name(), all).map_err(refused)?,
         intercept(LIVE, Event::MessageUpdate.name(), all).map_err(refused)?,
      ];
      let replies = [
         (Some(Method::Get), Api::Messages),
         (Some(Method::Get), Api::Pins),
         (None, Api::Search),
      ]
      .into_iter()
      .map(|(method, endpoint)| {
         intercept_responses(HISTORY, &Route {
            method,
            endpoint: endpoint.into(),
         })
      })
      .collect();
      let lines = [PLACEHOLDER, DETAILS]
         .into_iter()
         .map(|tag| decorate(tag, Decoration::MessageContent.name(), 0))
         .collect::<Result<Vec<_>, _>>()
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.replies = replies;
         state.lines = lines;
      });
      place_rows();
      Ok(())
   }

   async fn setting_changed(key: String, _value: settings::Value) {
      match key.as_str() {
         BLOCK_LABEL | UNBLOCK_LABEL => place_rows(),
         BLOCKED => {
            let ids = logic::ids(&written(BLOCKED));
            STATE.with_borrow_mut(|state| state.blocked = ids);
            save();
            show_hidden().await;
         },
         SHOW_GIF => show_hidden().await,
         _ => redraw(None),
      }
   }

   async fn setting_pressed(key: String) {
      if key == CLEAR {
         STATE.with_borrow_mut(|state| state.blocked.clear());
         save();
         show_hidden().await;
         toast("Sticker Blocker: every sticker is unblocked");
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(text) = cleaned(&payload.json())
         && let Err(err) = set_raw_json(payload, &text)
      {
         write(Level::Warn, &format!("sticker-blocker: sticker not hidden: {}", err.name()));
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(
      _tag: u32,
      _request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      // Most history has no blocked sticker, so look for an id before reading it.
      let text = body.text()?;
      let blocked = STATE.with_borrow(|state| state.blocked.clone());
      if !blocked.iter().any(|id| text.contains(&id.to_string())) {
         return None;
      }
      Some(Response {
         status,
         body: cleaned(&body.json()?)?,
      })
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      picked(tag, message).is_some()
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let Some((sticker, blocked)) = picked(tag, message) else {
         return;
      };
      set_blocked(&sticker, blocked);
      show(&message.json());
      if !blocked {
         show_hidden().await;
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      let stickers = hidden(id);
      if stickers.is_empty() {
         return None;
      }
      let text = match tag {
         PLACEHOLDER if switch(SHOW_PLACEHOLDER, true) => {
            logic::label(&written(PLACEHOLDER_TEXT), "Blocked sticker", 0)
         },
         DETAILS if switch(SHOW_MESSAGE, false) => logic::details(&stickers),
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
}
