mod logic;

use std::cell::RefCell;

use logic::Ask;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
   ui::notify,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "apiKey",
      title = "API key",
      description = "Your own key for the service below. Nothing is sent until you add one",
      default = "",
      secret
   )]
   key:         String,
   #[setting(
      key = "endpoint",
      title = "Service address",
      description = "Any OpenAI-style chat service, like https://api.openai.com/v1 or a local http://localhost:11434/v1",
      default = "https://api.openai.com/v1"
   )]
   endpoint:    String,
   #[setting(
      key = "model",
      title = "Model",
      description = "The model name the service knows",
      default = "gpt-4o-mini"
   )]
   model:       String,
   #[setting(
      key = "maxTokens",
      title = "Longest answer (tokens)",
      description = "The most the answer may use, 1 to 16384",
      default = 500.0
   )]
   max_tokens:  f64,
   #[setting(
      key = "temperature",
      title = "Temperature",
      description = "0 is steady and plain, 2 is wild",
      default = 0.7
   )]
   temperature: f64,
   #[setting(
      key = "systemPrompt",
      title = "Instructions",
      description = "Told to the model before each question. Empty sends none",
      default = "You are a helpful and friendly assistant. Respond concisely and clearly.",
      multiline
   )]
   system:      String,
   #[setting(
      key = "send",
      title = "Send the answer",
      description = "On sends the answer to the chat as you. Off shows it only to you",
      default = false
   )]
   send:        bool,
   #[setting(
      key = "enableNotifications",
      title = "Notify when the answer is ready",
      description = "Show a banner when the answer arrives",
      default = true
   )]
   notify:      bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

async fn ask(prompt: &str, options: &Options) -> Result<String, String> {
   if options.key.trim().is_empty() {
      return Err("add your API key in this plugin's settings first".to_owned());
   }
   if prompt.trim().is_empty() {
      return Err("type a question after /chatgpt".to_owned());
   }
   let url = logic::endpoint(&options.endpoint).ok_or("the service address must start with https://")?;
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=16384")]
   let max_tokens = options.max_tokens.clamp(1.0, 16_384.0) as u32;
   let body = logic::body(&Ask {
      model: options.model.trim(),
      system: &options.system,
      prompt,
      max_tokens,
      temperature: options.temperature,
   });
   let request = Request {
      method: Method::Post,
      url,
      headers: vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("Authorization".to_owned(), format!("Bearer {}", options.key.trim())),
      ],
      body: Some(body.into_bytes()),
   };
   let reply = fetch(request).await.map_err(|err| format!("could not reach the service ({err:?})"))?;
   let json = Value::parse(&String::from_utf8_lossy(&reply.body));
   if reply.status != 200 {
      let why = json
         .as_ref()
         .and_then(|json| json.get("error")?.get("message")?.text())
         .unwrap_or_else(|| format!("HTTP {}", reply.status));
      return Err(why);
   }
   json
      .and_then(|json| {
         let first = json.get("choices")?.items().into_iter().next()?;
         first.get("message")?.get("content")?.text()
      })
      .filter(|answer| !answer.trim().is_empty())
      .ok_or_else(|| "the service sent an empty answer".to_owned())
}

struct ChatGpt;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds /chatgpt, which asks an OpenAI-style chat service with your own key. The key starts empty",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ChatGpt {
   async fn init() -> Result<(), String> {
      let prompt = Parameter {
         name:        "prompt".to_owned(),
         description: "What to ask".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      };
      let command = declare(0, "chatgpt", "Ask ChatGPT, or another chat model, a question", None, &[prompt])
         .map_err(|err| format!("/chatgpt: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let prompt = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            CommandValue::Text(text) => Some(text),
            _ => None,
         })
         .unwrap_or_default();
      match ask(&prompt, &options).await {
         Ok(answer) => {
            if options.notify {
               notify("ChatGPT answered", None, false);
            }
            let answer = logic::fit(&answer);
            if options.send { Outcome::Send(answer) } else { Outcome::Reply(answer) }
         },
         Err(why) => Outcome::Reply(format!("ChatGPT: {why}.")),
      }
   }
}
