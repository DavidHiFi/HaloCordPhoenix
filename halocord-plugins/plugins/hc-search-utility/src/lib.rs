mod logic;

use std::cell::RefCell;

use logic::Definition;
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      declare,
   },
   entities::Message,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Engine {
   #[choice(value = "google", label = "Google")]
   Google,
   #[choice(value = "duckduckgo", label = "DuckDuckGo")]
   DuckDuckGo,
   #[choice(value = "brave", label = "Brave")]
   Brave,
   #[choice(value = "bing", label = "Bing")]
   Bing,
   #[choice(value = "yahoo", label = "Yahoo")]
   Yahoo,
   #[choice(value = "yandex", label = "Yandex")]
   Yandex,
   #[choice(value = "github", label = "GitHub")]
   GitHub,
   #[choice(value = "reddit", label = "Reddit")]
   Reddit,
   #[choice(value = "wikipedia", label = "Wikipedia")]
   Wikipedia,
   #[choice(value = "startpage", label = "Startpage")]
   Startpage,
   #[choice(value = "searx", label = "searX")]
   Searx,
   #[choice(value = "custom", label = "Custom")]
   Custom,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "defaultSearchEngine",
      title = "Search engine",
      description = "Used by the search command and by the message menu when you skip the list",
      default = Engine::Google
   )]
   engine:      Engine,
   #[setting(
      key = "customSearchEngine",
      title = "My own search link",
      description = "Custom search URL. Use {query} to control where the query is inserted.",
      default = "https://google.com/search?q={query}"
   )]
   custom:      String,
   #[setting(
      key = "webSearch",
      title = "Search the web in the message menu",
      description = "Adds Search the web to a message's menu, with every engine in a list",
      default = true
   )]
   web:         bool,
   #[setting(
      key = "imageSearch",
      title = "Search image in the message menu",
      description = "Adds Search image to the menu of messages with a picture, to find where it came from",
      default = true
   )]
   image:       bool,
   #[setting(
      key = "searchCommand",
      title = "Search command",
      description = "The name you type after the slash to search the web. Empty turns it off",
      default = "search"
   )]
   search_name: String,
   #[setting(
      key = "urbanCommand",
      title = "Urban Dictionary command",
      description = "The name you type after the slash to look up a word. Only you see the answer. Empty turns it off",
      default = "urban"
   )]
   urban_name:  String,
   #[setting(
      key = "urbanResultsAmount",
      title = "Urban Dictionary answers to weigh",
      description = "Amount of Urban Dictionary results to fetch before picking the best one.",
      default = 10.0
   )]
   urban_look:  f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Web,
   Image,
   Search,
   Urban,
}

#[derive(Default)]
struct Placed {
   web:    Option<Action>,
   image:  Option<Action>,
   search: Option<Command>,
   urban:  Option<Command>,
}

thread_local! {
   static PLACED: RefCell<Placed> = RefCell::new(Placed::default());
}

const fn index(engine: Engine) -> Option<usize> {
   Some(match engine {
      Engine::Google => 0,
      Engine::DuckDuckGo => 1,
      Engine::Brave => 2,
      Engine::Bing => 3,
      Engine::Yahoo => 4,
      Engine::Yandex => 5,
      Engine::GitHub => 6,
      Engine::Reddit => 7,
      Engine::Wikipedia => 8,
      Engine::Startpage => 9,
      Engine::Searx => 10,
      Engine::Custom => return None,
   })
}

/// The link template for list row `child`, or the chosen engine when there is none.
fn template(options: &Options, child: Option<u32>) -> String {
   let row = child.and_then(|child| usize::try_from(child).ok()).or_else(|| index(options.engine));
   match row.and_then(|row| logic::ENGINES.get(row)) {
      Some((_, link)) => (*link).to_owned(),
      None => options.custom.clone(),
   }
}

fn row(label: &str) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger: false }
}

fn place_actions(options: &Options) {
   let mut web_rows: Vec<Choice> = logic::ENGINES.iter().map(|(name, _)| row(name)).collect();
   web_rows.push(row("Custom"));
   let web = options.web.then(|| {
      let action = MessageAction {
         row:         row("Search the web"),
         priority:    0,
         conditional: true,
         children:    web_rows,
      };
      add_message_action(Hook::Web.into(), &action).ok()
   });
   let image = options.image.then(|| {
      let action = MessageAction {
         row:         row("Search image"),
         priority:    0,
         conditional: true,
         children:    logic::IMAGE_ENGINES.iter().map(|(name, _)| row(name)).collect(),
      };
      add_message_action(Hook::Image.into(), &action).ok()
   });
   PLACED.with_borrow_mut(|placed| {
      placed.web = web.flatten();
      placed.image = image.flatten();
   });
}

fn command_name(typed: &str) -> String {
   typed
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase()
}

fn place_command(hook: Hook, typed: &str) -> Option<Command> {
   let name = command_name(typed);
   if name.is_empty() {
      return None;
   }
   let (about, parameter, what) = match hook {
      Hook::Urban => ("Look a word up on Urban Dictionary", "word", "The word or phrase"),
      _ => ("Search the web in your browser", "query", "What to search for"),
   };
   let parameter = Parameter {
      name:        parameter.to_owned(),
      description: what.to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   match declare(hook.into(), &name, about, None, &[parameter]) {
      Ok(command) => Some(command),
      Err(err) => {
         toast(&format!("Search Utility: /{name} is unavailable ({err:?})"));
         None
      },
   }
}

fn place_commands(options: &Options) {
   PLACED.with_borrow_mut(|placed| {
      placed.search = None;
      placed.urban = None;
   });
   let search = place_command(Hook::Search, &options.search_name);
   let urban = place_command(Hook::Urban, &options.urban_name);
   PLACED.with_borrow_mut(|placed| {
      placed.search = search;
      placed.urban = urban;
   });
}

fn open(template: &str, query: &str) {
   let Some(link) = logic::search_link(template, query) else {
      toast("Search Utility: the search link must start with https://");
      return;
   };
   if open_url(&link).is_err() {
      toast("Search Utility could not open your browser");
   }
}

/// The message's first picture, from its files, then its embeds.
fn picture(message: &Message) -> Option<String> {
   let file = message.attachments().into_iter().find_map(|file| {
      let url = file.url()?;
      let name = file.filename().unwrap_or_else(|| url.clone());
      logic::is_picture(file.content_type().as_deref(), &name).then_some(url)
   });
   file.or_else(|| {
      message.embeds().into_iter().find_map(|embed| {
         embed.image().or_else(|| embed.thumbnail()).and_then(|media| media.url())
      })
   })
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

fn count(json: &Value, key: &str) -> i64 {
   json.get(key).and_then(|inner| inner.integer()).unwrap_or(0)
}

async fn urban(word: &str) -> Result<Vec<Definition>, String> {
   let request = Request {
      method:  Method::Get,
      url:     format!("https://api.urbandictionary.com/v0/define?term={}", logic::encode(word)),
      headers: vec![("Accept".to_owned(), "application/json".to_owned())],
      body:    None,
   };
   let reply = fetch(request).await.map_err(|err| format!("could not reach it ({err:?})"))?;
   if !(200..300).contains(&reply.status) {
      return Err(format!("it answered {}", reply.status));
   }
   let json = Value::parse(&String::from_utf8_lossy(&reply.body))
      .ok_or_else(|| "it sent something unreadable".to_owned())?;
   let list = json.get("list").map(|list| list.items()).unwrap_or_default();
   Ok(list
      .iter()
      .map(|entry| Definition {
         word:       text(entry, "word"),
         definition: text(entry, "definition"),
         example:    text(entry, "example"),
         link:       text(entry, "permalink"),
         up:         count(entry, "thumbs_up"),
         down:       count(entry, "thumbs_down"),
      })
      .collect())
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn look(options: &Options) -> usize {
   options.urban_look.round().clamp(1.0, 50.0) as usize
}

struct SearchUtility;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [http],
   description: "Search the web or reverse-search a picture from a message's menu, /search the web and /urban a word on Urban Dictionary",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SearchUtility {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      place_actions(&options);
      place_commands(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Web | OptionsKey::Image => place_actions(&options),
         OptionsKey::SearchName | OptionsKey::UrbanName => place_commands(&options),
         _ => {},
      }
   }

   fn action_visible(tag: Hook, message: &Message) -> bool {
      match tag {
         Hook::Image => picture(message).is_some(),
         _ => message.content().is_some_and(|content| !content.trim().is_empty()),
      }
   }

   async fn message_action(tag: Hook, child: Option<u32>, message: &Message) {
      let options = Options::load();
      if tag == Hook::Image {
         let Some(link) = picture(message) else {
            toast("This message has no picture");
            return;
         };
         let row = child.and_then(|child| usize::try_from(child).ok()).unwrap_or(0);
         let prefix = logic::IMAGE_ENGINES.get(row).unwrap_or(&logic::IMAGE_ENGINES[0]).1;
         open(prefix, &link);
         return;
      }
      match message.content() {
         Some(content) if !content.trim().is_empty() => open(&template(&options, child), &content),
         _ => toast("This message has no text to search"),
      }
   }

   async fn command(tag: Hook, args: String, _place: Place) -> Outcome {
      let options = Options::load();
      let words = args.trim();
      if words.is_empty() {
         return Outcome::Reply("Type what to look for after the command.".to_owned());
      }
      if tag != Hook::Urban {
         open(&template(&options, None), words);
         return Outcome::Reply(format!("Searching for \"{words}\" in your browser."));
      }
      match urban(words).await {
         Ok(found) => match logic::best(&found, look(&options)) {
            Some(best) => Outcome::Reply(logic::card(best)),
            None => Outcome::Reply(format!("Urban Dictionary has nothing for \"{words}\".")),
         },
         Err(err) => Outcome::Reply(format!("Urban Dictionary failed: {err}.")),
      }
   }
}
