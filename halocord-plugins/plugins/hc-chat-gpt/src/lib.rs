mod logic;

use std::cell::{
   Cell,
   RefCell,
};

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
      title = "Notifications",
      description = "Show notifications for errors and successes",
      default = true
   )]
   notify:      bool,
}

const ASK: u32 = 0;
const INFO: u32 = 1;

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
   /// Whether a question is out. Only one goes at a time.
   static ASKING: Cell<bool> = const { Cell::new(false) };
}

/// Holds the only place a question can take, and gives it back however the asking ends.
struct Turn;

impl Turn {
   fn take() -> Option<Self> {
      (!ASKING.replace(true)).then_some(Self)
   }
}

impl Drop for Turn {
   fn drop(&mut self) {
      ASKING.set(false);
   }
}

fn tell(options: &Options, title: &str, body: &str) {
   if options.notify {
      notify(title, Some(body), false);
   }
}

fn info(options: &Options) -> String {
   let usable = logic::usable(&options.key, &options.endpoint);
   format!(
      "**ChatGPT Configuration**\n\n**API Key**: {}\n**Model**: {}\n**Max Tokens**: {}\n**Temperature**: \
       {}\n**Status**: {}{}",
      if usable { "Configured" } else { "Not configured or invalid" },
      options.model.trim(),
      options.max_tokens,
      options.temperature,
      if ASKING.get() { "Processing" } else { "Ready" },
      if usable { "" } else { "\n\nConfigure your API key in the plugin settings." }
   )
}

async fn ask(prompt: &str, options: &Options) -> Result<String, String> {
   let url = logic::endpoint(&options.endpoint).ok_or("The service address must start with https:// or http://")?;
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
   let reply = fetch(request).await.map_err(|err| format!("Could not reach the service ({err:?})"))?;
   let json = Value::parse(&String::from_utf8_lossy(&reply.body));
   if reply.status != 200 {
      let why = json.as_ref().and_then(|json| json.get("error")?.get("message")?.text());
      return Err(logic::refusal(reply.status, why.as_deref()));
   }
   json
      .and_then(|json| {
         let first = json.get("choices")?.items().into_iter().next()?;
         first.get("message")?.get("content")?.text()
      })
      .map(|answer| answer.trim().to_owned())
      .filter(|answer| !answer.is_empty())
      .ok_or_else(|| "The service sent an empty answer".to_owned())
}

struct ChatGpt;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds /chatgpt, which asks an OpenAI-style chat service with your own key, and /chatgpt-info",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for ChatGpt {
   async fn init() -> Result<(), String> {
      let question = Parameter {
         name:        "question".to_owned(),
         description: "Your question for ChatGPT".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      };
      let commands = [
         declare(ASK, "chatgpt", "Ask ChatGPT a question", None, &[question]),
         declare(INFO, "chatgpt-info", "Display information about ChatGPT configuration", None, &[]),
      ];
      for command in commands {
         let command = command.map_err(|err| format!("/chatgpt: {err:?}"))?;
         COMMANDS.with_borrow_mut(|held| held.push(command));
      }
      let options = Options::load();
      let state = if logic::usable(&options.key, &options.endpoint) {
         "Plugin enabled successfully!"
      } else {
         "API key not configured. Configure your key in the plugin settings."
      };
      tell(&options, "ChatGPT Plugin", state);
      Ok(())
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      if tag == INFO {
         return Outcome::Reply(info(&options));
      }
      let question = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            CommandValue::Text(text) => Some(text),
            _ => None,
         })
         .filter(|text| !text.trim().is_empty());
      let Some(question) = question else {
         return Outcome::Reply("No question provided!".to_owned());
      };
      if !logic::usable(&options.key, &options.endpoint) {
         let why = "API key not configured or invalid. Configure your key in the ChatGPT plugin settings.";
         return Outcome::Reply(why.to_owned());
      }
      let Some(_turn) = Turn::take() else {
         return Outcome::Reply("A ChatGPT request is already in progress. Please wait...".to_owned());
      };
      match ask(&question, &options).await {
         Ok(answer) => {
            tell(&options, "ChatGPT", "Response generated successfully");
            if options.send {
               return Outcome::Send(logic::fit(&answer));
            }
            Outcome::Reply(format!("**ChatGPT** ({}):\n\n{answer}", options.model.trim()))
         },
         Err(why) => {
            tell(&options, "ChatGPT Error", &why);
            Outcome::Reply(format!("**ChatGPT Error**: {why}"))
         },
      }
   }
}
