//! More Commands: dice, coin flips, text changes, faces and pictures as slash commands.
//!
//! Equicord's version sent most answers through its own message calls. Here each command gives
//! back one message, sent as you or shown only to you. Every group of commands has its own switch,
//! the picture commands ask outside sites and stay off until you turn them on, and the whole plugin
//! ships switched off because most commands send messages as you.

mod logic;

use std::cell::{
   Cell as Counter,
   RefCell,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   messages_handler::Verdict,
};
use logic::{
   COMMANDS,
   Case,
   Group,
   Kind,
   Rng,
   Spec,
};
use sunbird::plugin::{
   commands::{
      Choice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   host::{
      current_user,
      now,
   },
   discord::{
      Interceptor,
      Method as RestMethod,
      Request as RestRequest,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   messages::{
      SendHook,
      hook_send,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::toast,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Ending {
   #[choice(value = "none", label = "No ending")]
   None,
   #[choice(value = "tongue", label = "👅")]
   Tongue,
   #[choice(value = "heart", label = "❤️")]
   Heart,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "faces",
      title = "Face commands",
      description = "/lenny, /smug, /uwu and 21 more: your message with a face after it",
      default = true
   )]
   faces:    bool,
   #[setting(
      key = "fun",
      title = "Fun commands",
      description = "/choose, /rolldice, /flipcoin, /ask, /randomnumber and /gifroulette",
      default = true
   )]
   fun:      bool,
   #[setting(
      key = "text",
      title = "Text commands",
      description = "/transform, /wordcount, /mock, /slap, /freaky, /morse and /uwuify",
      default = true
   )]
   text:     bool,
   #[setting(
      key = "local",
      title = "Only-you commands",
      description = "/ping, /echo and /gettime, which only you see",
      default = true
   )]
   local:    bool,
   #[setting(
      key = "pictures",
      title = "Picture commands",
      description = "/randomanimal and /nekos, which ask thecatapi.com, thedogapi.com and \
                     nekos.best for a picture",
      default = false
   )]
   pictures: bool,
   #[setting(
      key = "onlyMe",
      title = "Show answers only to me",
      description = "Show every answer only to you instead of sending it to the chat",
      default = false
   )]
   only_me:  bool,
   #[setting(
      key = "namePrefix",
      title = "Command name start",
      description = "Put this before every command name, like mc- for /mc-flipcoin, to keep \
                     them apart from other commands",
      default = ""
   )]
   prefix:   String,
   #[setting(
      key = "freakyEnding",
      title = "/freaky ending",
      description = "What /freaky puts after the text",
      default = Ending::None
   )]
   ending:   Ending,
   #[setting(
      key = "uwuEveryMessage",
      title = "uwuify every message",
      description = "Run every message you send or edit through /uwuify",
      default = false
   )]
   uwu_all:  bool,
}

/// Command tags start here, one per entry in `COMMANDS`.
const FIRST: u32 = 100;
const SEND: u32 = 1;
const EDIT: u32 = 2;

const FRECENCY: &str = "SELECT hex(v) FROM user_settings_proto WHERE k = 'settings.frecency'";

#[derive(Default)]
struct State {
   commands: Vec<Command>,
   hook:     Option<SendHook>,
   edit:     Option<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static DRAWS: Counter<u64> = const { Counter::new(0) };
}

fn rng() -> Rng {
   let draw = DRAWS.get().wrapping_add(1);
   DRAWS.set(draw);
   Rng::new(now() ^ draw.rotate_left(32))
}

fn on(options: &Options, group: Group) -> bool {
   match group {
      Group::Faces => options.faces,
      Group::Fun => options.fun,
      Group::Text => options.text,
      Group::Local => options.local,
      Group::Pictures => options.pictures,
   }
}

fn option(name: &str, description: &str, kind: OptionKind, required: bool) -> CommandOption {
   CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required,
      ..Default::default()
   }
}

fn text_choice(name: &str, value: &str) -> Choice {
   Choice {
      name:  name.to_owned(),
      value: ChoiceValue::Text(value.to_owned()),
   }
}

/// The options each kind of command takes.
fn options(kind: Kind) -> Vec<CommandOption> {
   use OptionKind::{
      Boolean,
      Integer,
      Text,
      User,
   };
   let text = |description: &str| option("text", description, Text, true);
   match kind {
      Kind::Face(_) => vec![option("message", "What to say before the face", Text, false)],
      Kind::Choose => vec![option("choices", "Things to pick from, split by commas", Text, true)],
      Kind::Roll => vec![CommandOption {
         min_value: Some(2.0),
         max_value: Some(1_000_000.0),
         ..option("sides", "How many sides the die has, 6 when left out", Integer, false)
      }],
      Kind::Ask => vec![option("question", "The yes or no question", Text, true)],
      Kind::Number => vec![
         option("min", "The smallest number", Integer, true),
         option("max", "The largest number", Integer, true),
      ],
      Kind::Transform => vec![
         text("The text to change"),
         CommandOption {
            choices: vec![
               text_choice("lower case", "lower"),
               text_choice("UPPER CASE", "upper"),
               text_choice("as typed", "same"),
            ],
            ..option("case", "Which case to write it in", Text, false)
         },
         CommandOption {
            min_value: Some(1.0),
            max_value: Some(50.0),
            ..option("repeat", "How many times to write it", Integer, false)
         },
         option("reverse", "Write it backwards", Boolean, false),
      ],
      Kind::WordCount => vec![text("The text to count")],
      Kind::Mock => vec![text("The text to mock")],
      Kind::Slap => vec![option("user", "Who to slap", User, true)],
      Kind::Freaky => vec![option("text", "The text to write, freaky when left out", Text, false)],
      Kind::Morse => vec![text("Text to turn into Morse code, or Morse code to read")],
      Kind::Uwu => vec![text("The text to uwuify")],
      Kind::Echo => vec![text("The text to show")],
      Kind::Animal => vec![CommandOption {
         choices: vec![text_choice("cat", "cat"), text_choice("dog", "dog")],
         ..option("animal", "Cat or dog", Text, true)
      }],
      Kind::Flip | Kind::GifRoulette | Kind::Neko | Kind::Ping | Kind::Time => Vec::new(),
   }
}

/// Declares every command whose group is on, dropping the rest.
fn declare() -> Result<(), String> {
   let settings = Options::load();
   STATE.with_borrow_mut(|state| state.commands.clear());
   let mut commands = Vec::new();
   let mut failed = Vec::new();
   for (at, spec) in COMMANDS.iter().enumerate() {
      if !on(&settings, spec.group) {
         continue;
      }
      let Some(name) = logic::command_name(&settings.prefix, spec.name) else {
         failed.push(spec.name.to_owned());
         continue;
      };
      let tag = FIRST + u32::try_from(at).unwrap_or(0);
      let shape = CommandShape::Options(options(spec.kind));
      match declare_command(tag, &name, spec.description, None, &shape) {
         Ok(command) => commands.push(command),
         Err(err) => failed.push(format!("/{name} ({err:?})")),
      }
   }
   STATE.with_borrow_mut(|state| state.commands = commands);
   if failed.is_empty() { Ok(()) } else { Err(format!("could not add {}", failed.join(", "))) }
}

/// Adds or removes the send and edit hooks to match the setting.
fn hook() {
   let want = Options::load().uwu_all;
   STATE.with_borrow_mut(|state| {
      if want && state.hook.is_none() {
         state.hook = Some(hook_send(SEND));
         state.edit = Some(intercept_requests(EDIT, &Route {
            method:   Some(RestMethod::Patch),
            endpoint: sunbird_sdk::Api::Message.into(),
         }));
      } else if !want {
         state.hook = None;
         state.edit = None;
      }
   });
}

/// The uwuified text, or `None` when the setting is off or there is nothing to change.
fn uwu(text: &str) -> Option<String> {
   if !Options::load().uwu_all || text.trim().is_empty() || text.starts_with('/') {
      return None;
   }
   Some(logic::uwuify(text, &mut rng()))
}

fn text_arg(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match &arg.value {
      OptionValue::Text(text) => Some(text.clone()),
      _ => None,
   })
}

fn int_arg(invocation: &Invocation, name: &str) -> Option<i64> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match arg.value {
      OptionValue::Integer(value) => Some(value),
      // Mobile reads numbers from typed words; a whole number may come as a float.
      #[allow(clippy::cast_possible_truncation)]
      OptionValue::Number(value) if value.is_finite() => Some(value as i64),
      _ => None,
   })
}

fn bool_arg(invocation: &Invocation, name: &str) -> Option<bool> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match arg.value {
      OptionValue::Boolean(value) => Some(value),
      _ => None,
   })
}

fn user_arg(invocation: &Invocation, name: &str) -> Option<u64> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match arg.value {
      OptionValue::User(id) | OptionValue::Mentionable(id) => Some(id),
      _ => None,
   })
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

/// One of your favourite GIF links from this computer's cache.
async fn random_gif() -> Result<String, String> {
   let rows = sql(FRECENCY.to_owned(), Vec::new()).await.map_err(|err| format!("{err:?}"))?.rows;
   let blob = cell_text(rows.first().and_then(|row| row.first()))
      .and_then(|hex| logic::unhex(&hex))
      .ok_or("no favourite GIF list in the cache yet")?;
   let gifs = logic::favorite_gifs(&blob);
   rng().pick(&gifs).cloned().ok_or_else(|| "you have no favourite GIFs".to_owned())
}

/// The JSON at `url`, for the picture commands.
async fn json(url: &str) -> Result<Value, String> {
   let response = fetch(Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: vec![("Accept".to_owned(), "application/json".to_owned())],
      body:    None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the site answered {}", response.status));
   }
   let body = String::from_utf8(response.body).map_err(|_| "the answer was not text")?;
   Value::parse(&body).ok_or_else(|| "the answer was not JSON".to_owned())
}

async fn animal(kind: &str) -> Result<String, String> {
   let site = if kind == "dog" { "thedogapi" } else { "thecatapi" };
   let found = json(&format!("https://api.{site}.com/v1/images/search")).await?;
   found
      .items()
      .first()
      .and_then(|item| item.get("url"))
      .and_then(|url| url.text())
      .ok_or_else(|| "no picture in the answer".to_owned())
}

async fn neko() -> Result<String, String> {
   let found = json("https://nekos.best/api/v2/neko").await?;
   found
      .get("results")
      .and_then(|results| results.items().into_iter().next())
      .and_then(|item| item.get("url"))
      .and_then(|url| url.text())
      .ok_or_else(|| "no picture in the answer".to_owned())
}

/// The command's message, and whether it only ever goes to you.
async fn answer(spec: &Spec, invocation: &Invocation, settings: &Options) -> (String, bool) {
   let text = |name: &str| text_arg(invocation, name).unwrap_or_default();
   let mut rng = rng();
   let picture = |result: Result<String, String>, what: &str| match result {
      Ok(url) => (url, false),
      Err(err) => (format!("Could not get a {what}: {err}"), true),
   };
   match spec.kind {
      Kind::Face(art) => (logic::with_face(&text("message"), art), false),
      Kind::Choose => match logic::choose(&text("choices"), &mut rng) {
         Some(choice) => (choice, false),
         None => ("Give me some choices split by commas".to_owned(), true),
      },
      Kind::Roll => (logic::roll(int_arg(invocation, "sides").unwrap_or(6), &mut rng), false),
      Kind::Flip => (logic::flip(&mut rng), false),
      Kind::Ask => (logic::ask(&text("question"), &mut rng), false),
      Kind::Number => {
         let min = int_arg(invocation, "min").unwrap_or(1);
         let max = int_arg(invocation, "max").unwrap_or(100);
         (logic::number(min, max, &mut rng), false)
      },
      Kind::GifRoulette => match random_gif().await {
         Ok(url) => (url, false),
         Err(err) => (format!("No GIF to send: {err}"), true),
      },
      Kind::Transform => {
         let case = match text("case").as_str() {
            "lower" => Case::Lower,
            "upper" => Case::Upper,
            _ => Case::Same,
         };
         let times = int_arg(invocation, "repeat").unwrap_or(1);
         let reverse = bool_arg(invocation, "reverse").unwrap_or(false);
         (logic::transform(&text("text"), case, times, reverse), false)
      },
      Kind::WordCount => (logic::word_count(&text("text")), true),
      Kind::Mock => (logic::mock(&text("text")), false),
      Kind::Slap => match (current_user(), user_arg(invocation, "user")) {
         (Some(me), Some(victim)) => (logic::slap(me, &format!("<@{victim}>")), false),
         _ => ("Pick someone to slap".to_owned(), true),
      },
      Kind::Freaky => {
         let ending = match settings.ending {
            Ending::None => None,
            Ending::Tongue => Some("👅"),
            Ending::Heart => Some("❤️"),
         };
         (logic::freaky(&text("text"), ending), false)
      },
      Kind::Morse => (logic::morse(&text("text")), false),
      Kind::Uwu => (logic::uwuify(&text("text"), &mut rng), false),
      Kind::Animal => picture(animal(&text("animal")).await, "picture"),
      Kind::Neko => picture(neko().await, "neko"),
      Kind::Ping => ("Pong!".to_owned(), true),
      Kind::Echo => (text("text"), true),
      Kind::Time => {
         let secs = now() / 1000;
         (format!("It is <t:{secs}:F>, <t:{secs}:R>."), true)
      },
   }
}

struct MoreCommands;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, http, messages, discord_write],
   description: "Dice, coin flips, text changes, faces and pictures as slash commands",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MoreCommands {
   async fn init() -> Result<(), String> {
      hook();
      declare()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      match key {
         OptionsKey::UwuAll => hook(),
         OptionsKey::OnlyMe | OptionsKey::Ending => {},
         _ => {
            if let Err(err) = declare() {
               toast(&format!("More Commands: {err}"));
            }
         },
      }
   }

   async fn invoked(tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      let settings = Options::load();
      let spec = tag
         .checked_sub(FIRST)
         .and_then(|at| usize::try_from(at).ok())
         .and_then(|at| COMMANDS.get(at));
      let Some(spec) = spec else { return Outcome::None };
      if !on(&settings, spec.group) {
         return Outcome::None;
      }
      let (message, private) = answer(spec, &invocation, &settings).await;
      if message.trim().is_empty() {
         Outcome::Reply("Nothing to send".to_owned())
      } else if private || settings.only_me {
         Outcome::Reply(message)
      } else {
         Outcome::Send(message)
      }
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      uwu(&text).map_or(Verdict::Keep, Verdict::Replace)
   }

   fn discord_request(_tag: u32, _request: RestRequest, body: &Body) -> RequestVerdict {
      let Some(json) = body.json() else {
         return RequestVerdict::Keep;
      };
      let Some(content) = json.get("content").and_then(|content| content.text()) else {
         return RequestVerdict::Keep;
      };
      let Some(out) = uwu(&content) else {
         return RequestVerdict::Keep;
      };
      if !json.set("content", &logic::quote(&out)) {
         return RequestVerdict::Keep;
      }
      RequestVerdict::Replace(json.to_text())
   }
}
