mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::Intensity;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::defer,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   messages::{
      SendHook,
      hook_send,
   },
   storage,
   types::Place,
   ui::toast,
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

const SEND: u32 = 0;
const TOGGLE: u32 = 1;
const ON_KEY: &str = "on";

#[derive(Default)]
struct State {
   _hook:    Option<SendHook>,
   _command: Option<Command>,
   next:     u64,
   pending:  BTreeMap<u64, (u64, String)>,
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

async fn post(channel: u64, text: &str) -> Result<(), String> {
   let body = format!("{{\"content\":{}}}", logic::quote(text));
   let write = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(body),
   };
   match send(write).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => Err(format!("Discord answered {}", response.status)),
      Err(err) => Err(err.name().to_owned()),
   }
}

struct TsundereTalk;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, http, discord_write],
   description: "Rewrites your outgoing messages in a cute tsundere voice with your own AI key",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TsundereTalk {
   async fn init() -> Result<(), String> {
      let command = declare(TOGGLE, "tsundere", "Turn Tsundere Talk on or off", None, &[])
         .map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state._hook = Some(hook_send(SEND));
         state._command = Some(command);
      });
      Ok(())
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      if !switched_on() || !logic::worth_rewriting(&text) || Options::load().key.trim().is_empty()
      {
         return Verdict::Keep;
      }
      let id = STATE.with_borrow_mut(|state| {
         state.next += 1;
         state.pending.insert(state.next, (channel, text));
         state.next
      });
      defer(SEND, id);
      Verdict::Drop
   }

   async fn deferred(_tag: u32, id: u64) {
      let Some((channel, text)) = STATE.with_borrow_mut(|state| state.pending.remove(&id)) else {
         return;
      };
      let out = match rewrite(&text).await {
         Ok(out) => out,
         Err(err) => {
            toast(&format!("Tsundere Talk sent it as typed: {err}"));
            text
         },
      };
      if let Err(err) = post(channel, &out).await {
         toast(&format!("Tsundere Talk could not send your message: {err}"));
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      let on = !switched_on();
      let _ = storage::set(ON_KEY, if on { "true" } else { "false" });
      let state = if on { "on" } else { "off" };
      let mut reply = format!("Tsundere Talk is {state}.");
      if on && Options::load().key.trim().is_empty() {
         reply.push_str(" Add your AI service key in its settings first.");
      }
      Outcome::Reply(reply)
   }
}
