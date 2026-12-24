mod logic;
#[path = "../../shared/hold.rs"]
mod hold;
#[path = "../../shared/title_bar.rs"]
mod title_bar;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event,
};
use logic::Intensity;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord::Request as Outgoing,
   entities::Body,
   gateway::Payload,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   log::{
      Level as Log,
      write,
   },
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Level {
   #[choice(value = "soft", label = "Soft")]
   Soft,
   #[choice(value = "normal", label = "Normal")]
   Normal,
   #[choice(value = "extra", label = "Extra")]
   Extra,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "intensity",
      title = "How tsundere",
      description = "How strong the rewrite is",
      default = Level::Soft
   )]
   intensity: Level,
   #[setting(
      key = "appendTilde",
      title = "Add a tilde",
      description = "Let the rewrite end with ~ when it fits",
      default = true
   )]
   tilde:     bool,
   #[setting(
      key = "apiUrl",
      title = "AI service address",
      description = "Any OpenAI-style chat completions address. Groq has a free tier",
      default = "https://api.groq.com/openai/v1/chat/completions"
   )]
   url:       String,
   #[setting(
      key = "apiKey",
      title = "AI service key",
      description = "Your own key for that service. Nothing is rewritten while this is empty",
      default = "",
      secret
   )]
   key:       String,
   #[setting(
      key = "model",
      title = "Model",
      description = "The model name the service expects",
      default = "llama-3.1-8b-instant"
   )]
   model:     String,
}

const REQUEST: u32 = 0;
const TOGGLE: u32 = 1;
const CREATE: u32 = 2;
const WORK: u32 = 3;
const BUTTON: u32 = 4;
const ON_KEY: &str = "on";

#[derive(Default)]
struct State {
   _command: Option<Command>,
   button:   Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn switched_on() -> bool {
   storage::get(ON_KEY).is_none_or(|value| value != "false")
}

async fn rewrite(text: &str) -> Result<String, String> {
   let options = Options::load();
   let level = match options.intensity {
      Level::Soft => Intensity::Soft,
      Level::Normal => Intensity::Normal,
      Level::Extra => Intensity::Extra,
   };
   let model = if options.model.trim().is_empty() { logic::DEFAULT_MODEL } else { &options.model };
   let url = if options.url.trim().is_empty() { logic::DEFAULT_URL } else { options.url.trim() };
   let body = logic::chat_body(model, &logic::system_prompt(level, options.tilde), text);
   let request = Request {
      method:  Method::Post,
      url:     url.to_owned(),
      headers: vec![
         ("Authorization".to_owned(), format!("Bearer {}", options.key.trim())),
         ("Content-Type".to_owned(), "application/json".to_owned()),
      ],
      body:    Some(body.into_bytes()),
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the AI service answered {}", response.status));
   }
   let json = Json::parse(&String::from_utf8_lossy(&response.body)).ok_or("no JSON answer")?;
   let answer = json
      .get("choices")
      .map(|choices| choices.items())
      .and_then(|choices| choices.into_iter().next())
      .and_then(|choice| choice.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .ok_or("the answer had no text")?;
   Ok(logic::accept(text, &answer))
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    format!("Tsundere Talk: {}", if on { "On" } else { "Off" }),
      icon:     Some(Icon::Mana("Chat".to_owned())),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn switch(on: bool) {
   if let Err(err) = storage::set(ON_KEY, if on { "true" } else { "false" }) {
      write(Log::Warn, &format!("saving the switch: {}", err.name()));
   }
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on));
      }
   });
}

fn place_button() {
   let placed = Node::create(BUTTON, &look(switched_on()))
      .map_err(|err| err.to_string())
      .and_then(|node| match title_bar::attach(&node) {
         Ok(mounted) => Ok((node, mounted)),
         Err(err) => Err(err.name().to_owned()),
      });
   match placed {
      Ok(button) => STATE.with_borrow_mut(|state| state.button = Some(button)),
      Err(err) => write(Log::Info, &format!("no title bar button: {err}")),
   }
}

struct TsundereTalk;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http, gateway, discord_write, rewrite],
   description: "Rewrites your outgoing messages in a cute tsundere voice with your own AI key",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TsundereTalk {
   async fn init() -> Result<(), String> {
      let command = declare(TOGGLE, "tsundere", "Turn Tsundere Talk on or off", None, &[])
         .map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| state._command = Some(command));
      place_button();
      hold::start(REQUEST, CREATE)
   }

   fn discord_request(_tag: u32, request: Outgoing, body: &Body) -> RequestVerdict {
      hold::hold(&request, body, WORK, |text| {
         switched_on()
            && logic::worth_rewriting(text)
            && !Options::load().key.trim().is_empty()
      })
   }

   async fn deferred(_tag: u32, _id: u64) {
      hold::drain(async |text| match rewrite(text).await {
         Ok(out) => Some(out),
         Err(err) => {
            toast(&format!("Tsundere Talk sent it as typed: {err}"));
            None
         },
      })
      .await;
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      hold::created(payload);
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         let on = !switched_on();
         switch(on);
         if on && Options::load().key.trim().is_empty() {
            toast("Add your AI service key in Tsundere Talk's settings first");
         }
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      let on = !switched_on();
      switch(on);
      let state = if on { "on" } else { "off" };
      let mut reply = format!("Tsundere Talk is {state}.");
      if on && Options::load().key.trim().is_empty() {
         reply.push_str(" Add your AI service key in its settings first.");
      }
      Outcome::Reply(reply)
   }
}
