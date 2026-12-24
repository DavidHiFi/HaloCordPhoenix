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
      Branch,
      Choice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      Subcommand,
      declare_command,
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

const FLAG: u32 = 0;
const DRAW: u32 = 1;
const SEEN: u32 = 2;

const KEY: &str = "flags";

#[derive(Default)]
struct State {
   flags:    HashMap<u64, (Kind, String)>,
   /// Message id to author id, learnt from the gateway and the client's cache.
   authors:  HashMap<u64, u64>,
   /// Messages already looked up in the cache, found or not.
   asked:    HashSet<u64>,
   decor:    Option<Decorator>,
   command:  Option<Command>,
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

fn set(user: Option<u64>, kind: Option<&str>, text: Option<&str>) -> String {
   let Some(user) = user else {
      return "Pick someone to label.".to_owned();
   };
   let kind = kind.and_then(Kind::parse).unwrap_or(Kind::Info);
   let text = text.unwrap_or_default().trim().to_owned();
   if text.is_empty() {
      return "The label cannot be empty.".to_owned();
   }
   let said = format!("Labelled <@{user}> as {text}.");
   STATE.with_borrow_mut(|state| state.flags.insert(user, (kind, text)));
   save();
   said
}

fn remove(user: Option<u64>) -> String {
   let Some(user) = user else {
      return "Pick someone to unlabel.".to_owned();
   };
   if STATE.with_borrow_mut(|state| state.flags.remove(&user)).is_none() {
      return format!("<@{user}> has no label.");
   }
   save();
   format!("Removed the label from <@{user}>.")
}

fn list() -> String {
   let mut rows: Vec<String> = STATE.with_borrow(|state| {
      state
         .flags
         .iter()
         .map(|(id, (kind, text))| format!("- <@{id}>: {}", logic::label(*kind, text)))
         .collect()
   });
   rows.sort();
   if rows.is_empty() { "Nobody has a label.".to_owned() } else { rows.join("\n") }
}

/// `/flag set`, `/flag delete` and `/flag list`.
fn shape() -> CommandShape {
   let option = |name: &str, description: &str, kind: OptionKind, choices: Vec<Choice>| CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required: true,
      choices,
      ..Default::default()
   };
   let branch = |name: &str, description: &str, options: Vec<CommandOption>| {
      Branch::Subcommand(Subcommand { name: name.to_owned(), description: description.to_owned(), options })
   };
   let kinds = Kind::ALL
      .into_iter()
      .map(|kind| Choice {
         name:  kind.title().to_owned(),
         value: ChoiceValue::Text(kind.name().to_owned()),
      })
      .collect();
   CommandShape::Subcommands(vec![
      branch("set", "Attach a label to a user", vec![
         option("user", "Who to label", OptionKind::User, Vec::new()),
         option("type", "How the label should look", OptionKind::Text, kinds),
         option("message", "What the label should say", OptionKind::Text, Vec::new()),
      ]),
      branch("delete", "Remove the label from a user", vec![option(
         "user",
         "Who to unlabel",
         OptionKind::User,
         Vec::new(),
      )]),
      branch("list", "Show everyone with a label", Vec::new()),
   ])
}

struct UserFlags;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Attach a label under a person's messages with /flag set",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for UserFlags {
   async fn init() -> Result<(), String> {
      let flags = load();
      let command = declare_command(FLAG, "flag", "Label someone's messages", None, &shape())
         .map_err(|err| format!("{err:?}"))?;
      let decor = decorate(DRAW, Decoration::MessageContent.name(), 4)
         .map_err(|err| format!("{err:?}"))?;
      let all = Filter { channel: None, guild: None, author: None };
      let watch = subscribe(SEEN, "MESSAGE_CREATE", all).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.flags = flags;
         state.command = Some(command);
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

   async fn invoked(_tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      let (mut user, mut kind, mut text) = (None, None, None);
      for argument in invocation.arguments {
         match (argument.name.as_str(), argument.value) {
            ("user", OptionValue::User(id)) => user = Some(id),
            ("type", OptionValue::Text(value)) => kind = Some(value),
            ("message", OptionValue::Text(value)) => text = Some(value),
            _ => {},
         }
      }
      Outcome::Reply(match invocation.path.last().map(String::as_str) {
         Some("set") => set(user, kind.as_deref(), text.as_deref()),
         Some("delete") => remove(user),
         _ => list(),
      })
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
