mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      Parameter,
      ParameterKind,
      declare,
   },
   types::Place,
   ui::toast,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Engine {
   #[choice(value = "Google", label = "Google")]
   Google,
   #[choice(value = "Bing", label = "Bing")]
   Bing,
   #[choice(value = "Yahoo", label = "Yahoo")]
   Yahoo,
   #[choice(value = "DuckDuckGo", label = "DuckDuckGo")]
   DuckDuckGo,
   #[choice(value = "Baidu", label = "Baidu")]
   Baidu,
   #[choice(value = "Yandex", label = "Yandex")]
   Yandex,
   #[choice(value = "Ecosia", label = "Ecosia")]
   Ecosia,
   #[choice(value = "Ask", label = "Ask")]
   Ask,
   #[choice(value = "AOL", label = "AOL")]
   Aol,
   #[choice(value = "LetMeGoogleThatForYou", label = "LetMeGoogleThatForYou")]
   LetMeGoogleThatForYou,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "hyperlink", title = "Hyperlink", description = "If the sent link should hyperlink with the query as the label", default = false)]
   hyperlink: bool,
   #[setting(key = "embed", title = "Embed", description = "If the sent link should render an embed", default = true)]
   embed:     bool,
   #[setting(key = "defaultEngine", title = "Search engine", description = "The search engine to use", default = Engine::Google)]
   engine:    Engine,
   #[setting(key = "customEngineURL", title = "Custom engine URL", description = "The URL of the engine you wish to use, up to where the query goes, like https://example.com/?q=. Empty uses the engine above", default = "")]
   custom:    String,
   #[setting(key = "command", title = "Command name", description = "The slash command to type", default = "googlethat")]
   command:   String,
}

const COMMAND: u32 = 1;

thread_local! {
   static COMMAND_HANDLE: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn base(engine: Engine) -> &'static str {
   let index = match engine {
      Engine::Google => 0,
      Engine::Bing => 1,
      Engine::Yahoo => 2,
      Engine::DuckDuckGo => 3,
      Engine::Baidu => 4,
      Engine::Yandex => 5,
      Engine::Ecosia => 6,
      Engine::Ask => 7,
      Engine::Aol => 8,
      Engine::LetMeGoogleThatForYou => 9,
   };
   logic::ENGINES[index].1
}

fn place_command(options: &Options) {
   let name = logic::command_name(&options.command);
   COMMAND_HANDLE.with_borrow_mut(|handle| *handle = None);
   let input = Parameter {
      name:        "input".to_owned(),
      description: "The search query".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   match declare(COMMAND, &name, "Send a search engine link", None, &[input]) {
      Ok(command) => COMMAND_HANDLE.with_borrow_mut(|handle| *handle = Some(command)),
      Err(err) => toast(&format!("Google That: /{name} is unavailable ({err:?})")),
   }
}

struct GoogleThat;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Adds a command that sends a search engine link for what you type",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Running the command sends the link as a message from you",
)]
impl Plugin for GoogleThat {
   async fn init() -> Result<(), String> {
      place_command(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Command {
         place_command(&settings);
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let query = args.trim();
      if query.is_empty() {
         return Outcome::Reply("Type something to search for".to_owned());
      }
      let options = Options::load();
      Outcome::Send(logic::message(query, base(options.engine), &options.custom, options.hyperlink, options.embed))
   }
}
