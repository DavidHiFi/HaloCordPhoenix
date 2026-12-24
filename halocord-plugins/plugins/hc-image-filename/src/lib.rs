//! Image Filename (Vencord's ImageFilename): each picture's file name, shown under its
//! message.
//!
//! The original puts the name in a tooltip on hover; Sunbird has no hover tooltip for
//! pictures, so the name is a line under the message instead (see the README).

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Picture;
use sunbird::plugin::{
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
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
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showFullUrl",
      title = "Show the full link",
      description = "Show the whole link instead of just the file name. Links from GIF sites always show whole, since they have no meaningful file name",
      default = false
   )]
   show_full: bool,
   #[setting(
      key = "embeds",
      title = "Include link previews",
      description = "Also name pictures and videos from link previews, not only uploads",
      default = true
   )]
   embeds:    bool,
}

const LINE: u32 = 1;
const CREATE: u32 = 2;
const UPDATE: u32 = 3;
/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MOST_MESSAGES: usize = 4000;

#[derive(Default)]
struct State {
   line:      Option<Decorator>,
   _events:   Vec<Subscription>,
   /// The pictures in each message seen: (file name, link, from a link preview).
   pictures:  HashMap<u64, Vec<Picture>>,
   /// Messages already asked the cache about.
   asked:     HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(id);
      }
   });
}

fn remember(id: u64, pictures: Vec<Picture>) {
   STATE.with_borrow_mut(|state| {
      if state.pictures.len() >= MOST_MESSAGES {
         state.pictures.clear();
         state.asked.clear();
      }
      state.pictures.insert(id, pictures);
   });
}

/// Every picture `message` carries: attachments, then link preview pictures and videos.
fn pictures_of(message: &Message) -> Vec<Picture> {
   let mut found: Vec<Picture> = Vec::new();
   for attachment in message.attachments() {
      if let Some(url) = attachment.url().or_else(|| attachment.proxy_url()) {
         found.push((attachment.filename(), url, false));
      }
   }
   for embed in message.embeds() {
      for media in [embed.image(), embed.video(), embed.thumbnail()].into_iter().flatten() {
         if let Some(url) = media.url().or_else(|| media.proxy_url()) {
            found.push((None, url, true));
         }
      }
   }
   found
}

fn text_of(entry: &Value, key: &str) -> Option<String> {
   entry.get(key).and_then(|value| value.text())
}

/// Every picture in message JSON Discord's cache holds for `id` (or the drawn copy's
/// shape): attachments first, then link preview media.
fn pictures_in(json: &Value) -> Vec<Picture> {
   let mut found: Vec<Picture> = Vec::new();
   if let Some(list) = json.get("attachments") {
      for attachment in list.items() {
         if let Some(url) = text_of(&attachment, "url").or_else(|| text_of(&attachment, "proxy_url")) {
            found.push((text_of(&attachment, "filename"), url, false));
         }
      }
   }
   if let Some(list) = json.get("embeds") {
      for embed in list.items() {
         for key in ["image", "video", "thumbnail"] {
            if let Some(media) = embed.get(key)
               && let Some(url) = text_of(&media, "url").or_else(|| text_of(&media, "proxy_url"))
            {
               found.push((None, url, true));
            }
         }
      }
   }
   found
}

/// The pictures in message `id`, read from the client's cache when it was not seen arrive.
async fn cached_pictures(id: u64) -> Vec<Picture> {
   if let Some(pictures) = STATE.with_borrow(|state| state.pictures.get(&id).cloned()) {
      return pictures;
   }
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1";
   let rows = sql(query.to_owned(), vec![format!("%:{id:020}")]).await.ok();
   let pictures = rows
      .and_then(|rows| rows.rows.into_iter().next()?.into_iter().next())
      .and_then(|cell| match cell {
         Cell::Text(text) => Some(text),
         Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
         _ => None,
      })
      .and_then(|text| Value::parse(&text))
      .map(|json| pictures_in(&json))
      .unwrap_or_default();
   remember(id, pictures.clone());
   pictures
}

struct ImageFilename;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Image Filename: shows each picture's file name under its message; GIF links show their full link",
   version: "0.1.0",
   author: "Halo (from Vencord's ImageFilename)",
)]
impl Plugin for ImageFilename {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let events = vec![
         subscribe(CREATE, Event::MessageCreate.name(), all)
            .map_err(|err| format!("MESSAGE_CREATE: {}", err.name()))?,
         subscribe(UPDATE, Event::MessageUpdate.name(), all)
            .map_err(|err| format!("MESSAGE_UPDATE: {}", err.name()))?,
      ];
      let line = decorate(LINE, Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state._events = events;
         state.line = Some(line);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      redraw(None);
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let (Some(id), Some(message)) = (payload.id(), payload.message()) else {
         return;
      };
      remember(id, pictures_of(&message));
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let pictures = STATE.with_borrow_mut(|state| {
         let Some(pictures) = state.pictures.get(&id) else {
            if state.asked.insert(id) {
               defer(LINE, id);
            }
            return None;
         };
         Some(
            pictures
               .iter()
               .filter(|(_, _, embed)| options.embeds || !*embed)
               .cloned()
               .collect::<Vec<Picture>>(),
         )
      })?;
      let lines = logic::lines(&pictures, options.show_full);
      (!lines.is_empty()).then(|| Rendered {
         pieces: vec![Piece { text: lines.join("\n"), color: None, icons: Vec::new() }],
         tint:   None,
      })
   }

   async fn deferred(_tag: u32, id: u64) {
      cached_pictures(id).await;
      STATE.with_borrow_mut(|state| {
         state.asked.remove(&id);
      });
      redraw(Some(id));
   }
}
