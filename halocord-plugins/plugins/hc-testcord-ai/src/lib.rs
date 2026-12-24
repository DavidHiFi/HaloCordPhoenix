#[path = "../../shared/cache.rs"]
mod cache;
mod chat;
mod logic;
mod tasks;
#[path = "../../shared/title_bar.rs"]
mod title_bar;
#[path = "../../shared/window.rs"]
mod window;

use std::cell::RefCell;

use logic::{
   Action,
   History,
};
use exports::sunbird::plugin::ui_handler::Event;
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
   entities::Message,
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action as Row,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MessageAction,
      Mounted,
      Node,
      add_message_action,
      toast,
   },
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
   #[setting(
      key = "titleBarButton",
      title = "Title bar button",
      description = "Shows a button in the title bar that opens the chat window",
      default = true
   )]
   button:      bool,
   #[setting(
      key = "discordActions",
      title = "Let it act in Discord",
      description = "In the chat window, ask it to message a friend or join a voice channel. It \
                     checks with you before each one. Your friends' names go to the AI service with \
                     those questions",
      default = false
   )]
   act:         bool,
}

const ASK: u32 = 1;
const OPEN: u32 = 2;
const ROW: u32 = 3;

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Row>> = const { RefCell::new(None) };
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
   match declare(ASK, &name, about, None, &[parameter]) {
      Ok(command) => COMMAND.set(Some(command)),
      Err(err) => toast(&format!("AI Chat: /{name} is unavailable ({err:?})")),
   }
}

/// Where the chosen service is, the key it takes and the model it runs.
struct Service {
   base:  String,
   key:   String,
   model: String,
}

/// The chosen service, or why it can't be asked yet.
fn service(options: &Options) -> Result<Service, String> {
   match options.provider {
      Provider::Groq => {
         if options.groq_key.trim().is_empty() {
            return Err("add your Groq key in AI Chat's settings first".to_owned());
         }
         Ok(Service {
            base:  "https://api.groq.com/openai/v1".to_owned(),
            key:   options.groq_key.trim().to_owned(),
            model: options.groq_model.clone(),
         })
      },
      Provider::Custom => {
         let base = options.custom_base.trim();
         if !base.starts_with("https://") && !base.starts_with("http://") {
            return Err("add the other service's address in AI Chat's settings first".to_owned());
         }
         Ok(Service {
            base:  base.to_owned(),
            key:   options.custom_key.trim().to_owned(),
            model: options.custom_model.clone(),
         })
      },
   }
}

impl Options {
   fn model(&self) -> &str {
      match self.provider {
         Provider::Groq => &self.groq_model,
         Provider::Custom => &self.custom_model,
      }
   }

   /// Saves `model` for the chosen service. False when it could not be saved.
   fn pick_model(&self, model: &str) -> bool {
      let key = match self.provider {
         Provider::Groq => "groqModel",
         Provider::Custom => "customModel",
      };
      HISTORY.with_borrow_mut(History::clear);
      settings::set(key, &SettingValue::Text(model.to_owned()))
   }
}

/// Asks the service and reads its answer, or says in plain words why there is none.
async fn call(method: Method, url: String, key: &str, body: Option<String>) -> Result<Value, String> {
   let mut headers = vec![
      ("Accept".to_owned(), "application/json".to_owned()),
      ("Content-Type".to_owned(), "application/json".to_owned()),
   ];
   if !key.is_empty() {
      headers.push(("Authorization".to_owned(), format!("Bearer {key}")));
   }
   let request = Request { method, url, headers, body: body.map(String::into_bytes) };
   let reply = fetch(request)
      .await
      .map_err(|err| format!("the service could not be reached ({err:?})"))?;
   let json = Value::parse(&String::from_utf8_lossy(&reply.body));
   if (200..300).contains(&reply.status) {
      return json.ok_or_else(|| "the service's answer made no sense".to_owned());
   }
   let why = json
      .and_then(|json| json.get("error")?.get("message")?.text())
      .unwrap_or_default();
   Err(match reply.status {
      401 | 403 => "the service turned the key down. Check it in AI Chat's settings".to_owned(),
      429 => "the service says too many questions; wait a moment".to_owned(),
      status if why.is_empty() => format!("the service answered {status}"),
      status => format!("the service answered {status}: {why}"),
   })
}

/// The service's answer to `turns`, at most `limit` of its tokens long.
async fn complete(
   options: &Options,
   system: &str,
   temperature: f64,
   turns: &[logic::Turn],
   limit: Option<u32>,
) -> Result<String, String> {
   let service = service(options)?;
   if service.model.trim().is_empty() {
      return Err("choose a model in AI Chat's settings first".to_owned());
   }
   let body = logic::body(&service.model, system, temperature, turns, limit);
   call(Method::Post, logic::endpoint(&service.base), &service.key, Some(body))
      .await?
      .get("choices")
      .and_then(|choices| choices.items().into_iter().next())
      .and_then(|choice| choice.get("message")?.get("content")?.text())
      .filter(|answer| !answer.trim().is_empty())
      .ok_or_else(|| "the service sent no answer".to_owned())
}

/// The models the service offers.
async fn models(options: &Options) -> Result<Vec<String>, String> {
   let service = service(options)?;
   let answer = call(Method::Get, logic::models(&service.base), &service.key, None).await?;
   let list = answer.get("data").or_else(|| answer.get("models")).unwrap_or(answer);
   let mut names: Vec<String> = list
      .items()
      .iter()
      .filter_map(|model| {
         model
            .text()
            .or_else(|| model.get("id")?.text())
            .or_else(|| model.get("name")?.text())
      })
      .collect();
   names.sort_unstable();
   names.dedup();
   if names.is_empty() {
      return Err("the service listed no models".to_owned());
   }
   Ok(names)
}

async fn ask(question: String) -> Result<String, String> {
   let options = Options::load();
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let keep = options.memory.clamp(0.0, 50.0) as usize;
   let mut turns = HISTORY.with_borrow(|history| history.turns.clone());
   if keep == 0 {
      turns.clear();
   }
   turns.push(logic::Turn { mine: true, text: question.clone(), pictures: Vec::new() });
   let answer = complete(&options, &options.system, options.temperature, &turns, None).await?;
   if keep > 0 {
      HISTORY.with_borrow_mut(|history| {
         history.push(true, question, keep);
         history.push(false, answer.clone(), keep);
      });
   }
   Ok(answer)
}

/// The button by the window's own, where the original has its toolbox row.
fn show_button(on: bool) {
   BUTTON.set(None);
   if !on {
      return;
   }
   let made = Node::create(OPEN, &Component::Button(Button {
      label:    "AI Chat".to_owned(),
      icon:     Some(Icon::Mana("Robot".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   }))
   .and_then(|node| title_bar::attach(&node));
   match made {
      Ok(button) => BUTTON.set(Some(button)),
      Err(err) => write(Level::Warn, &format!("title bar button: {}", err.name())),
   }
}

fn show_row() -> Result<(), String> {
   let row = MessageAction {
      row:         Choice {
         label:  "Ask AI Chat".to_owned(),
         icon:   Some(Icon::Mana("Robot".to_owned())),
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(ROW, &row).map_err(|err| format!("message row: {}", err.name()))?;
   ACTION.set(Some(action));
   Ok(())
}

struct AiChat;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, gateway, discord_write, voice],
   description: "Chat with Groq or another OpenAI-style service using your own key: a chat window, a message menu row and /ai",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for AiChat {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      place_command(&options.name);
      show_button(options.button);
      show_row()
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Provider | OptionsKey::GroqModel | OptionsKey::CustomModel => {
            HISTORY.with_borrow_mut(History::clear);
            chat::service_changed();
         },
         OptionsKey::Button => show_button(options.button),
         _ => {},
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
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

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message.content().is_some_and(|text| !text.trim().is_empty())
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      if let Some(text) = message.content() {
         chat::ask_about(text.trim().to_owned()).await;
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => chat::show().await,
         (chat::ROOT, Event::Dismissed) => chat::closed(),
         (chat::DRAFT, Event::Input(text)) => chat::typed(text),
         (chat::DRAFT, Event::Submit(text)) => {
            chat::typed(text);
            chat::send_draft().await;
         },
         (chat::MODEL, Event::Input(model)) => chat::picked_model(&model),
         (tag, Event::Press) => chat::press(tag).await,
         _ => {},
      }
   }
}
