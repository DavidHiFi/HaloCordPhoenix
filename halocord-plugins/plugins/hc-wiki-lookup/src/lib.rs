mod logic;

use std::cell::RefCell;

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
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "language",
      title = "Wikipedia language",
      description = "Which Wikipedia to search, by its short code such as en, de or fr",
      default = "en"
   )]
   language: String,
   #[setting(
      key = "send",
      title = "Send it",
      description = "Post the summary in the channel. Off shows it only to you",
      default = false
   )]
   send:     bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

/// Looks `query` up and returns the reply text, whatever happened.
async fn look_up(query: &str, lang: &str) -> String {
   let request = Request {
      method:  Method::Get,
      url:     logic::summary_url(lang, query),
      headers: Vec::new(),
      body:    None,
   };
   let Ok(response) = fetch(request).await else {
      return "Couldn't reach Wikipedia right now.".to_owned();
   };
   if !(200..300).contains(&response.status) {
      return logic::not_found(query);
   }
   let Some(json) = Json::parse(&String::from_utf8_lossy(&response.body)) else {
      return "Couldn't reach Wikipedia right now.".to_owned();
   };
   let summary = logic::Summary {
      kind:    json.get("type").and_then(|value| value.text()),
      title:   json.get("title").and_then(|value| value.text()),
      extract: json.get("extract").and_then(|value| value.text()),
      url:     json
         .get("content_urls")
         .and_then(|urls| urls.get("desktop"))
         .and_then(|desktop| desktop.get("page"))
         .and_then(|page| page.text()),
   };
   logic::reply(query, lang, &summary)
}

struct WikiLookup;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds /wiki, which shows the Wikipedia summary for a topic",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WikiLookup {
   async fn init() -> Result<(), String> {
      let command = declare(0, "wiki", "Look something up on Wikipedia", None, &[Parameter {
         name:        "message".to_owned(),
         description: "What to look up".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      }])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let Some(query) = arguments.into_iter().find_map(|argument| {
         match argument.value {
            Value::Text(text) if !text.trim().is_empty() => Some(text),
            _ => None,
         }
      }) else {
         return Outcome::None;
      };
      let options = Options::load();
      let text = look_up(&query, &options.language).await;
      if options.send { Outcome::Send(text) } else { Outcome::Reply(text) }
   }
}
