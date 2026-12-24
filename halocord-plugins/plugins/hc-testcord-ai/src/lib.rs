mod logic;

use std::cell::RefCell;

use logic::{
   Action,
   History,
};
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      declare,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
   ui::toast,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Provider {
   #[choice(value = "groq", label = "Groq")]
   Groq,
   #[choice(value = "custom", label = "Another OpenAI-style service")]
   Custom,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "ai"
   )]
   name:        String,
   #[setting(
      key = "provider",
      title = "Service",
      description = "Who answers. Groq has a free tier; get a key at console.groq.com/keys",
      default = Provider::Groq
   )]
   provider:    Provider,
   #[setting(
      key = "groqApiKey",
      title = "Groq key",
      description = "Your own Groq key. Nothing is sent until you add one",
      default = "",
      secret
   )]
   groq_key:    String,
   #[setting(
      key = "groqModel",
      title = "Groq model",
      description = "The model Groq runs",
      default = "llama-3.3-70b-versatile"
   )]
   groq_model:  String,
   #[setting(
      key = "customBaseUrl",
      title = "Other service address",
      description = "The address before /chat/completions, like https://example.com/v1",
      default = ""
   )]
   custom_base: String,
   #[setting(
      key = "customApiKey",
      title = "Other service key",
      description = "The key for the other service. Leave it empty if it needs none",
      default = "",
      secret
   )]
   custom_key:  String,
   #[setting(
      key = "customModel",
      title = "Other service model",
      description = "The model name the other service expects",
      default = ""
   )]
   custom_model: String,
   #[setting(
      key = "systemPrompt",
      title = "Personality",
      description = "What the AI is told before your first question",
      default = "You are a helpful assistant inside Discord. Answer clearly and briefly.",
      multiline
   )]
   system:      String,
   #[setting(
      key = "temperature",
      title = "Creativity",
      description = "0 is precise, 1 is creative",
      default = 0.7
   )]
   temperature: f64,
   #[setting(
      key = "memory",
      title = "Questions remembered",
      description = "How many earlier questions and answers go with each new one. 0 forgets each time",
      default = 6.0
   )]
   memory:      f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ask,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static HISTORY: RefCell<History> = RefCell::new(History::default());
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
   let name = if name.is_empty() { "ai".to_owned() } else { name };
   let parameter = Parameter {
      name:        "question".to_owned(),
      description: "What to ask, or reset to start a new chat".to_owned(),
      kind:        ParameterKind::Text,
      required:    false,
   };
   let about = "Ask an AI. The answer is only shown to you";
   match declare(Hook::Ask.into(), &name, about, None, &[parameter]) {
      Ok(command) => COMMAND.set(Some(command)),
      Err(err) => toast(&format!("AI Chat: /{name} is unavailable ({err:?})")),
   }
}

/// The address, key and model for the chosen service, or why it can't be asked yet.
fn service(options: &Options) -> Result<(String, String, String), String> {
   match options.provider {
      Provider::Groq => {
         if options.groq_key.trim().is_empty() {
            return Err("Add your Groq key in AI Chat's settings first.".to_owned());
         }
         Ok((
            logic::endpoint("https://api.groq.com/openai/v1"),
            options.groq_key.trim().to_owned(),
            options.groq_model.clone(),
         ))
      },
      Provider::Custom => {
         let base = options.custom_base.trim();
         if !base.starts_with("https://") && !base.starts_with("http://") {
            return Err("Add the other service's address in AI Chat's settings first.".to_owned());
         }
         if options.custom_model.trim().is_empty() {
            return Err("Add the other service's model in AI Chat's settings first.".to_owned());
         }
         Ok((
            logic::endpoint(base),
            options.custom_key.trim().to_owned(),
            options.custom_model.clone(),
         ))
      },
   }
}

async fn ask(question: String) -> Result<String, String> {
   let options = Options::load();
   let (url, key, model) = service(&options)?;
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let keep = options.memory.clamp(0.0, 50.0) as usize;
   let mut turns = HISTORY.with_borrow(|history| history.turns.clone());
   if keep == 0 {
      turns.clear();
   }
   turns.push(logic::Turn { mine: true, text: question.clone() });
   let body = logic::body(&model, &options.system, options.temperature, &turns);
   let mut headers = vec![
      ("Accept".to_owned(), "application/json".to_owned()),
      ("Content-Type".to_owned(), "application/json".to_owned()),
   ];
   if !key.is_empty() {
      headers.push(("Authorization".to_owned(), format!("Bearer {key}")));
   }
   let request = Request { method: Method::Post, url, headers, body: Some(body.into_bytes()) };
   let reply = fetch(request)
      .await
      .map_err(|err| format!("the service could not be reached ({err:?})"))?;
   let text = String::from_utf8_lossy(&reply.body);
   let json = Value::parse(&text);
   if !(200..300).contains(&reply.status) {
      let why = json
         .as_ref()
         .and_then(|json| json.get("error"))
         .and_then(|error| error.get("message").and_then(|message| message.text()))
         .unwrap_or_default();
      return Err(match reply.status {
         401 | 403 => "the service turned the key down. Check it in AI Chat's settings".to_owned(),
         429 => "the service says too many questions; wait a moment".to_owned(),
         status if why.is_empty() => format!("the service answered {status}"),
         status => format!("the service answered {status}: {why}"),
      });
   }
   let answer = json
      .as_ref()
      .and_then(|json| json.get("choices"))
      .and_then(|choices| choices.items().into_iter().next())
      .and_then(|choice| choice.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .filter(|answer| !answer.trim().is_empty())
      .ok_or_else(|| "the service sent no answer".to_owned())?;
   if keep > 0 {
      HISTORY.with_borrow_mut(|history| {
         history.push(true, question, keep);
         history.push(false, answer.clone(), keep);
      });
   }
   Ok(answer)
}

struct AiChat;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [http],
   description: "Adds /ai: ask Groq or another OpenAI-style service with your own key; only you see the answer",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for AiChat {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Provider | OptionsKey::GroqModel | OptionsKey::CustomModel => {
            HISTORY.with_borrow_mut(History::clear);
         },
         _ => {},
      }
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let reply = match logic::action(&args) {
         Action::Help => logic::HELP.to_owned(),
         Action::Reset => {
            HISTORY.with_borrow_mut(History::clear);
            "Started a new chat.".to_owned()
         },
         Action::Ask(question) => match ask(question).await {
            Ok(answer) => logic::clip(&answer, logic::MAX_REPLY),
            Err(err) => format!("AI Chat: {err}."),
         },
      };
      Outcome::Reply(reply)
   }
}
