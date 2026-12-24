mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Count;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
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
      key = "minWords",
      title = "Shortest message counted",
      description = "Messages with fewer words than this get no line. The original counted from 6",
      default = 6.0
   )]
   least: f64,
   #[setting(
      key = "showCharacters",
      title = "Count characters too",
      description = "Add the number of characters after the words",
      default = true
   )]
   chars: bool,
   #[setting(
      key = "color",
      title = "Text colour",
      description = "Hex colour of the line, like #949BA4. Leave empty for Discord's own",
      default = ""
   )]
   color: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Line,
   MessageCreate,
   MessageUpdate,
}

#[derive(sunbird_sdk::FromJson)]
struct Message {
   content: Option<String>,
}

/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MAX_REMEMBERED: usize = 8000;

#[derive(Default)]
struct State {
   counts: HashMap<u64, Count>,
   read:   HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static LINE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn remember(id: u64, content: &str) {
   STATE.with_borrow_mut(|state| {
      if state.counts.len() >= MAX_REMEMBERED {
         state.counts.clear();
         state.read.clear();
      }
      state.counts.insert(id, logic::count(content));
   });
}

fn color(hex: &str) -> Option<u32> {
   let hex = hex.trim().trim_start_matches('#');
   (hex.len() == 6)
      .then(|| u32::from_str_radix(hex, 16).ok())
      .flatten()
      .map(|rgb| 0xFF00_0000 | rgb)
}

fn redraw(id: Option<u64>) {
   LINE.with_borrow(|line| {
      if let Some(line) = line {
         line.invalidate(id);
      }
   });
}

/// Reads message `id` from the client's cache, for messages loaded before the plugin saw them.
async fn read_cache(id: u64) {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned();
   let Ok(rows) = sql(query, vec![format!("%:{id:020}")]).await else {
      return;
   };
   let text = match rows.rows.into_iter().next().and_then(|row| row.into_iter().next()) {
      Some(Cell::Text(text)) => text,
      Some(Cell::Blob(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
      _ => return,
   };
   if let Some(content) = Message::parse(&text).and_then(|message| message.content) {
      remember(id, &content);
   }
}

struct WordCount;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Shows how many words and characters a message has, under the message",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WordCount {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      SUBSCRIPTIONS.set(vec![
         subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all)?,
      ]);
      let line = decorate(Hook::Line.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      LINE.set(Some(line));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw(None);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let Some(id) = payload.id() else {
         return;
      };
      // An edit that leaves the text alone carries none; keep what we know.
      let Some(content) = payload.content() else {
         return;
      };
      remember(id, &content);
      if matches!(tag, Hook::MessageUpdate) {
         redraw(Some(id));
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let count = STATE.with_borrow_mut(|state| {
         let known = state.counts.get(&id).copied();
         if known.is_none() && state.read.insert(id) {
            defer(Hook::Line.into(), id);
         }
         known
      })?;
      let options = Options::load();
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      let least = options.least.clamp(0.0, 10_000.0) as usize;
      let line = logic::line(count, least, options.chars)?;
      Some(Rendered {
         pieces: vec![Piece { text: line, color: color(&options.color), icons: Vec::new() }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      read_cache(id).await;
      if STATE.with_borrow(|state| state.counts.contains_key(&id)) {
         redraw(Some(id));
      }
   }
}
