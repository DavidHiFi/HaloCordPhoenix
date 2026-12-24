mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as Arg,
      declare,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
   ui::{
      Choice,
      choose,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "prompt",
      title = "Persona",
      description = "How your messages should be rewritten",
      default = "Rewrite the message in a playful, cute voice. Keep its meaning, language, links, mentions, emojis and formatting. Do not answer the message or add explanations.",
      multiline
   )]
   prompt:      String,
   #[setting(
      key = "endpoint",
      title = "AI address",
      description = "An OpenAI-style chat completions address. Groq's free tier works with your own key",
      default = "https://api.groq.com/openai/v1/chat/completions"
   )]
   endpoint:    String,
   #[setting(
      key = "apiKey",
      title = "API key",
      description = "Your own key for the AI address. Left empty, nothing is sent anywhere",
      default = "",
      secret
   )]
   key:         String,
   #[setting(key = "model", title = "Model", description = "The model name the AI address takes", default = "llama-3.1-8b-instant")]
   model:       String,
   #[setting(
      key = "temperature",
      title = "Creativity",
      description = "0 sticks close to your words, 2 is wild",
      default = 0.7
   )]
   temperature: f64,
   #[setting(
      key = "preview",
      title = "Show before sending",
      description = "Show the rewrite with Send, Send my original and Cancel",
      default = true
   )]
   preview:     bool,
   #[setting(
      key = "maxGrowth",
      title = "Longest rewrite (times the original)",
      description = "Refuse rewrites longer than this many times your text. 0 allows any length up to Discord's limit",
      default = 3.0
   )]
   growth:      f64,
   #[setting(key = "command", title = "Command name", description = "The slash command to type, without the slash", default = "persona")]
   command:     String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn choice(label: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   None,
      danger: false,
   }
}

fn register(name: &str) {
   COMMAND.set(None);
   let name = name.trim().trim_start_matches('/').to_lowercase();
   let name = if name.is_empty() { "persona".to_owned() } else { name };
   let text = [Parameter {
      name:        "text".to_owned(),
      description: "What to say, before the persona rewrites it".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   }];
   COMMAND.set(declare(0, &name, "Rewrites your message in your persona's voice, then sends it", None, &text).ok());
}

async fn rewrite(options: &Options, text: &str) -> Result<String, String> {
   let key = options.key.trim();
   if key.is_empty() {
      return Err("Add your API key in Personify's settings first".to_owned());
   }
   let body = logic::request(options.model.trim(), &options.prompt, text, options.temperature);
   let response = fetch(Request {
      method:  Method::Post,
      url:     options.endpoint.trim().to_owned(),
      headers: vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("Authorization".to_owned(), format!("Bearer {key}")),
      ],
      body:    Some(body.into_bytes()),
   })
   .await
   .map_err(|err| format!("Couldn't reach the AI: {err:?}"))?;
   let reply = String::from_utf8_lossy(&response.body).into_owned();
   let json = Value::parse(&reply);
   if !(200..300).contains(&response.status) {
      let why = json
         .as_ref()
         .and_then(|json| json.get("error"))
         .and_then(|error| error.get("message").and_then(|message| message.text()).or_else(|| error.text()));
      return Err(why.unwrap_or_else(|| format!("The AI returned HTTP {}", response.status)));
   }
   json
      .and_then(|json| json.get("choices"))
      .and_then(|choices| choices.items().into_iter().next())
      .and_then(|first| first.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .ok_or_else(|| "The AI's answer had no text".to_owned())
}

struct Personify;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http],
   description: "/persona rewrites what you type in a voice you describe, using your own AI key, then sends it",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Personify {
   async fn init() -> Result<(), String> {
      register(&Options::load().command);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Command) {
         register(&settings.command);
      }
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let Some(text) = arguments.into_iter().find_map(|argument| {
         match argument.value {
            Arg::Text(text) => Some(text),
            _ => None,
         }
      }) else {
         return Outcome::Reply("Type something after the command".to_owned());
      };
      if logic::skip(&text) {
         return Outcome::Send(text);
      }
      let options = Options::load();
      let rewritten = match rewrite(&options, &text).await {
         Ok(reply) => logic::accept(&text, &reply, options.growth),
         Err(err) => return Outcome::Reply(err),
      };
      let Some(rewritten) = rewritten else {
         return Outcome::Reply("The rewrite was empty or too long, so nothing was sent".to_owned());
      };
      if !options.preview {
         return Outcome::Send(rewritten);
      }
      let buttons = vec![choice("Send"), choice("Send my original"), choice("Cancel")];
      match choose(Some("Persona rewrite".to_owned()), Some(rewritten.clone()), buttons).await {
         Some(0) => Outcome::Send(rewritten),
         Some(1) => Outcome::Send(text),
         _ => Outcome::None,
      }
   }
}
