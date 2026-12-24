mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   host::{
      running_on,
      sunbird_version,
   },
   types::{
      Place,
      Platform,
   },
   ui::{
      copy,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "versions"
   )]
   name: String,
   #[setting(
      key = "copy",
      title = "Copy it too",
      description = "Also put the text on the clipboard, ready to paste into a bug report",
      default = false
   )]
   copy: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn system() -> &'static str {
   match running_on() {
      Platform::Windows => "Windows",
      Platform::Linux => "Linux",
      Platform::Macos => "macOS",
      Platform::Android => "Android",
      Platform::Ios => "iOS",
   }
}

fn place_command(name: &str) {
   COMMAND.set(None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   let name = if name.is_empty() { "versions".to_owned() } else { name };
   match register(0, &name, "Shows your HaloCord build and system, only to you", None) {
      Ok(command) => COMMAND.set(Some(command)),
      Err(err) => toast(&format!("Versions: /{name} is unavailable ({err:?})")),
   }
}

struct Versions;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Adds /versions, which shows your HaloCord build and system only to you",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for Versions {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Name) {
         place_command(&options.name);
      }
   }

   async fn command(_tag: u32, _args: String, _place: Place) -> Outcome {
      let text = logic::report(&sunbird_version(), system(), env!("CARGO_PKG_VERSION"));
      if Options::load().copy {
         copy(&text);
      }
      Outcome::Reply(text)
   }
}
