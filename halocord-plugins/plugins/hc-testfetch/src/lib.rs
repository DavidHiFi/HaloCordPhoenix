mod logic;

use std::cell::{
   Cell,
   RefCell,
};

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
   discord::get,
   host::{
      Platform,
      local_offset,
      now,
      running_on,
      sunbird_version,
   },
   json::Value as Json,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "allowSend",
      title = "Allow posting the card",
      description = "Let /halofetch send:true post the card in chat as you",
      default = false
   )]
   allow_send: bool,
}

const FETCH: u32 = 0;

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static STARTED: Cell<u64> = const { Cell::new(0) };
}

fn platform() -> &'static str {
   match running_on() {
      Platform::Windows => "Windows",
      Platform::Linux => "Linux",
      Platform::Macos => "macOS",
      Platform::Android => "Android",
      Platform::Ios => "iOS",
   }
}

fn offset() -> String {
   let Some(seconds) = local_offset(now()) else {
      return String::new();
   };
   let sign = if seconds < 0 { '-' } else { '+' };
   let minutes = seconds.unsigned_abs() / 60;
   format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

async fn me() -> (String, String) {
   let Ok(response) = get("/users/@me".to_owned()).await else {
      return ("unknown".to_owned(), String::new());
   };
   let json = Json::parse(&response.body);
   let field = |key: &str| json.as_ref().and_then(|json| json.get(key)?.text()).unwrap_or_default();
   let name = field("username");
   let name = if name.is_empty() { "unknown".to_owned() } else { name };
   (name, field("locale"))
}

fn parameter(name: &str, description: &str) -> Parameter {
   Parameter {
      name:        name.to_owned(),
      description: description.to_owned(),
      kind:        ParameterKind::Boolean,
      required:    false,
   }
}

struct Testfetch;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "An info card about your HaloCord setup, for bug reports",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Testfetch {
   async fn init() -> Result<(), String> {
      let command = declare(FETCH, "halofetch", "Show your HaloCord info card", None, &[
         parameter("send", "Post the card in chat (needs Allow posting the card)"),
         parameter("json", "Plain JSON instead of the card"),
      ])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.with_borrow_mut(|slot| *slot = Some(command));
      STARTED.set(now());
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let flag = |name: &str| {
         arguments.iter().any(|argument| {
            argument.name == name && matches!(argument.value, Value::Boolean(true))
         })
      };
      let (user, locale) = me().await;
      let rows = [
         ("client", format!("HaloCord {}", sunbird_version())),
         ("os", platform().to_owned()),
         ("locale", locale),
         ("time zone", offset()),
         ("uptime", logic::uptime(now().saturating_sub(STARTED.get()) / 1000)),
      ];
      let text = if flag("json") { logic::json(&user, &rows) } else { logic::card(&user, &rows) };
      if flag("send") && Options::load().allow_send {
         Outcome::Send(text)
      } else {
         Outcome::Reply(text)
      }
   }
}
