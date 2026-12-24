mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Kind;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
   json::Value as Json,
   log::{
      Level,
      write,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::Place,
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
      key = "colored",
      title = "Colour the label",
      description = "Draw each label in its kind's colour",
      default = true
   )]
   colored: bool,
}

const SET: u32 = 0;
const REMOVE: u32 = 1;
const LIST: u32 = 2;
const DRAW: u32 = 3;
const SEEN: u32 = 4;

const KEY: &str = "flags";

#[derive(Default)]
struct State {
   flags:    HashMap<u64, (Kind, String)>,
   /// Message id to author id, learnt from the gateway and the client's cache.
   authors:  HashMap<u64, u64>,
   /// Messages already looked up in the cache, found or not.
   asked:    HashSet<u64>,
   decor:    Option<Decorator>,
   commands: Vec<Command>,
   watch:    Option<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load() -> HashMap<u64, (Kind, String)> {
   let Some(saved) = storage::get(KEY).and_then(|text| Json::parse(&text)) else {
      return HashMap::new();
   };
   saved
      .entries()
      .into_iter()
      .filter_map(|(id, flag)| {
         let kind = Kind::parse(&flag.get("type")?.text()?)?;
         Some((id.parse().ok()?, (kind, flag.get("text")?.text()?)))
      })
      .collect()
}

fn save() {
   let flags: Vec<(u64, Kind, String)> = STATE.with_borrow(|state| {
      state.flags.iter().map(|(id, (kind, text))| (*id, *kind, text.clone())).collect()
   });
   if let Err(err) = storage::set(KEY, &logic::encode(&flags)) {
      write(Level::Warn, &format!("user-flags: saving failed: {}", err.name()));
   }
   STATE.with_borrow(|state| {
      if let Some(decor) = &state.decor {
         decor.invalidate(None);
      }
   });
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

/// Reads message `id`'s author from the client's cache, then redraws it.
async fn look_up(id: u64) {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned();
   let Ok(rows) = sql(query, vec![format!("%:{id:020}")]).await else {
      return;
   };
   let text = match rows.rows.into_iter().next().and_then(|row| row.into_iter().next()) {
      Some(Cell::Text(text)) => text,
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes).unwrap_or_default(),
      _ => return,
   };
   let author = Json::parse(&text)
      .and_then(|message| message.get("author")?.get("id")?.text())
      .and_then(|id| id.parse::<u64>().ok());
   if let Some(author) = author {
      STATE.with_borrow_mut(|state| state.authors.insert(id, author));
      STATE.with_borrow(|state| {
         if let Some(decor) = &state.decor {
            decor.invalidate(Some(id));
         }
      });
   }
}

fn run(tag: u32, arguments: Vec<Argument>) -> String {
   let (mut user, mut kind, mut text) = (None, None, None);
   for argument in arguments {
      match (argument.name.as_str(), argument.value) {
         ("user", Value::User(id)) => user = Some(id),
         ("type", Value::Text(value)) => kind = Some(value),
         ("message", Value::Text(value)) => text = Some(value),
         _ => {},
      }
   }
   match tag {
      SET => {
         let Some(user) = user else {
            return "Pick someone to label.".to_owned();
         };
         let Some(kind) = kind.as_deref().and_then(Kind::parse) else {
            return "The type is danger, warning, info or positive.".to_owned();
         };
         let text = text.unwrap_or_default().trim().to_owned();
         if text.is_empty() {
            return "Write what the label should say.".to_owned();
         }
         STATE.with_borrow_mut(|state| state.flags.insert(user, (kind, text.clone())));
         save();
         format!("<@{user}> now shows {}", logic::label(kind, &text))
      },
      REMOVE => {
         let Some(user) = user else {
            return "Pick someone.".to_owned();
         };
         let had = STATE.with_borrow_mut(|state| state.flags.remove(&user)).is_some();
         save();
         if had { format!("Took <@{user}>'s label off.") } else { "They had no label.".to_owned() }
      },
      _ => {
         let mut rows: Vec<String> = STATE.with_borrow(|state| {
            state
               .flags
               .iter()
               .map(|(id, (kind, text))| format!("- <@{id}>: {}", logic::label(*kind, text)))
               .collect()
         });
         rows.sort();
         if rows.is_empty() { "Nobody has a label.".to_owned() } else { rows.join("\n") }
      },
   }
}

struct UserFlags;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Attach a label under a person's messages with /flag",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for UserFlags {
   async fn init() -> Result<(), String> {
      let flags = load();
      let kind = "danger, warning, info or positive";
      let commands = vec![
         declare(SET, "flag", "Attach a label to someone", None, &[
            parameter("user", "Who to label", ParameterKind::User, true),
            parameter("type", kind, ParameterKind::Text, true),
            parameter("message", "What the label should say", ParameterKind::Text, true),
         ]),
         declare(REMOVE, "unflag", "Take someone's label off", None, &[parameter(
            "user",
            "Whose label to take off",
            ParameterKind::User,
            true,
         )]),
         declare(LIST, "flags", "List everyone with a label", None, &[]),
      ]
      .into_iter()
      .collect::<Result<Vec<_>, _>>()
      .map_err(|err| format!("{err:?}"))?;
      let decor = decorate(DRAW, Decoration::MessageContent.name(), 4)
         .map_err(|err| format!("{err:?}"))?;
      let all = Filter { channel: None, guild: None, author: None };
      let watch = subscribe(SEEN, "MESSAGE_CREATE", all).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.flags = flags;
         state.commands = commands;
         state.decor = Some(decor);
         state.watch = Some(watch);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      STATE.with_borrow(|state| {
         if let Some(decor) = &state.decor {
            decor.invalidate(None);
         }
      });
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      Outcome::Reply(run(tag, arguments))
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      if let (Some(id), Some(author)) = (payload.id(), payload.author()) {
         STATE.with_borrow_mut(|state| state.authors.insert(id, author));
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let (kind, text) = STATE.with_borrow_mut(|state| {
         let Some(author) = state.authors.get(&id).copied() else {
            if state.asked.insert(id) {
               defer(DRAW, id);
            }
            return None;
         };
         state.flags.get(&author).cloned()
      })?;
      let color = Options::load().colored.then(|| kind.color());
      let piece = Piece { text: logic::label(kind, &text), color, icons: Vec::new() };
      Some(Rendered { pieces: vec![piece], tint: None })
   }

   async fn deferred(_tag: u32, id: u64) {
      look_up(id).await;
   }
}
