mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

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
      key = "prefix",
      title = "Prefix",
      description = "The character or characters a tone tag starts with",
      default = "/"
   )]
   prefix:    String,
   #[setting(
      key = "customIndicators",
      title = "Your own tags",
      description = "Extra tags and what they mean, like jk=Joking; srs=Serious. These win over the built-in ones",
      default = ""
   )]
   custom:    String,
   #[setting(
      key = "label",
      title = "Label",
      description = "Text at the start of the line under the message. Leave empty for none",
      default = ""
   )]
   label:     String,
   #[setting(
      key = "skipCode",
      title = "Skip code",
      description = "Ignore tags inside `code`",
      default = true
   )]
   skip_code: bool,
   #[setting(
      key = "color",
      title = "Text colour",
      description = "Hex colour of the line, like #949BA4. Leave empty for Discord's own",
      default = ""
   )]
   color:     String,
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
const MAX_REMEMBERED: usize = 4000;

#[derive(Default)]
struct State {
   /// Message text, kept only when it could hold a tag.
   texts: HashMap<u64, Option<String>>,
   /// Messages whose cache rows were asked for already.
   read:  HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static LINE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn remember(id: u64, content: Option<String>) {
   let prefix = Options::load().prefix;
   let prefix = if prefix.is_empty() { "/".to_owned() } else { prefix };
   let kept = content.filter(|text| text.contains(prefix.as_str()));
   STATE.with_borrow_mut(|state| {
      if state.texts.len() >= MAX_REMEMBERED {
         state.texts.clear();
         state.read.clear();
      }
      state.texts.insert(id, kept);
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
   remember(id, Message::parse(&text).and_then(|message| message.content));
}

struct ToneIndicators;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Explains tone tags like /j or /srs under the messages that use them",
   version: "0.1.0",
   author: "HaloCord (from Equicord's ToneIndicators by justjxke)",
   enabled: false,
)]
impl Plugin for ToneIndicators {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      SUBSCRIPTIONS.set(vec![
         subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all)?,
      ]);
      let line = decorate(Hook::Line.into(), Decoration::MessageContentMarkup.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      LINE.set(Some(line));
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if let OptionsKey::Prefix = key {
         STATE.with_borrow_mut(|state| {
            state.texts.clear();
            state.read.clear();
         });
      }
      redraw(None);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let Some(id) = payload.id() else {
         return;
      };
      let content = payload.content();
      // An edit that leaves the text alone carries none; keep what we know.
      if matches!(tag, Hook::MessageUpdate) && content.is_none() {
         return;
      }
      remember(id, content);
      if matches!(tag, Hook::MessageUpdate) {
         redraw(Some(id));
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let text = STATE.with_borrow_mut(|state| {
         let Some(known) = state.texts.get(&id) else {
            if state.read.insert(id) {
               defer(Hook::Line.into(), id);
            }
            return None;
         };
         known.clone()
      })?;
      let options = Options::load();
      let custom = logic::custom(&options.custom);
      let found = logic::find(&text, &options.prefix, &custom, options.skip_code);
      let line = logic::line(&found, &options.prefix, &options.label)?;
      Some(Rendered {
         pieces: vec![Piece {
            text:  line,
            color: color(&options.color),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      read_cache(id).await;
      if STATE.with_borrow(|state| state.texts.get(&id).is_some_and(Option::is_some)) {
         redraw(Some(id));
      }
   }
}
