use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::{
      Body,
      Message,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   json::Value,
   rewrite::intercept,
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "others", title = "On other people's messages", description = "Hide the edited label on messages other people sent", default = true)]
   others: bool,
   #[setting(key = "own", title = "On your own messages", description = "Hide the edited label on messages you sent", default = true)]
   own:    bool,
}

const LIVE: u32 = 1;
const HISTORY: u32 = 2;

#[derive(Default)]
struct State {
   _live:    Vec<Subscription>,
   _history: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Clears `edited_timestamp` when the settings cover whoever sent the message.
fn clear(json: &Value) {
   if json.get("edited_timestamp").is_none_or(|stamp| stamp.text().is_none()) {
      return;
   }
   let options = Options::load();
   let author = json.get("author").and_then(|author| author.get("id")).and_then(|id| id.text());
   let mine = match (author, current_user()) {
      (Some(author), Some(me)) => author == me.to_string(),
      _ => false,
   };
   if (mine && options.own) || (!mine && options.others) {
      json.set("edited_timestamp", "null");
   }
}

fn clear_message(message: &Message) {
   clear(&message.json());
}

struct NoEditedTimestamp;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_write],
   description: "Hides the edited label on messages",
   version: "0.1.0",
   author: "HaloCord (from TestCord's NoEditedTimestamp by Sharp)",
)]
impl Plugin for NoEditedTimestamp {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let live = [Event::MessageCreate, Event::MessageUpdate]
         .into_iter()
         .map(|event| intercept(LIVE, event.name(), all).map_err(|err| err.name().to_owned()))
         .collect::<Result<Vec<_>, _>>()?;
      let route = |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let history = vec![
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Messages)),
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Pins)),
         intercept_responses(HISTORY, &route(None, Api::Search)),
         intercept_responses(HISTORY, &route(Some(Method::Patch), Api::Message)),
      ];
      STATE.set(State { _live: live, _history: history });
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      clear(&payload.json());
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            clear_message(&message);
         }
      }
      None
   }
}
