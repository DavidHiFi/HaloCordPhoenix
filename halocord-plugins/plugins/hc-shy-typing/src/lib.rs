mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use logic::{
   Rules,
   Seen,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::{
      intercept_requests,
      intercept_responses,
   },
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::{
      Kind,
      Value,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "currentVC",
      title = "Always in my voice channel",
      description = "Always show you are typing in the voice channel you are in",
      default = true
   )]
   voice:   bool,
   #[setting(
      key = "threshold",
      title = "Server wait (seconds)",
      description = "Typing shows on a server only if you sent a message there within this many seconds",
      default = 300.0
   )]
   server:  f64,
   #[setting(
      key = "thresholdInDms",
      title = "DM wait (seconds)",
      description = "The same, for DMs and group DMs",
      default = 86400.0
   )]
   private: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Typing,
   History,
   Ready,
   MessageCreate,
   Voice,
}

#[derive(Default)]
struct State {
   seen:  Seen,
   hooks: Vec<Subscription>,
   calls: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn secs(value: f64) -> u64 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let secs = value.clamp(0.0, 31_536_000.0) as u64;
   secs
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|inner| inner.unsigned())
}

fn learn_ready(json: &Value) {
   let private: Vec<u64> = json
      .get("private_channels")
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items().iter().filter_map(|channel| id(channel, "id")).collect())
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      for channel in private {
         state.seen.mark_private(channel);
      }
   });
}

fn learn_message(payload: &Payload, me: u64) {
   if payload.author() != Some(me) {
      return;
   }
   let (Some(channel), Some(message)) = (payload.channel(), payload.id()) else {
      return;
   };
   let private = payload.guild().is_none();
   STATE.with_borrow_mut(|state| {
      if private {
         state.seen.mark_private(channel);
      }
      state.seen.spoke(channel, logic::sent_ms(message));
   });
}

fn learn_voice(json: &Value, me: u64) {
   if id(json, "user_id") == Some(me) {
      let channel = id(json, "channel_id");
      STATE.with_borrow_mut(|state| state.seen.set_voice(channel));
   }
}

struct ShyTyping;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_write],
   description: "Shows you typing only where you spoke lately or are in voice",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ShyTyping {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(Hook::Ready.into(), Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all())
            .map_err(gateway)?,
         subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all()).map_err(gateway)?,
      ];
      let route =
         |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let calls = vec![
         intercept_requests(Hook::Typing.into(), &route(Some(Method::Post), Api::Typing)),
         intercept_responses(Hook::History.into(), &route(Some(Method::Get), Api::Messages)),
      ];
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.calls = calls;
      });
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let Some(me) = current_user() else {
         return;
      };
      match tag {
         Hook::Ready => learn_ready(&payload.json()),
         Hook::MessageCreate => learn_message(payload, me),
         Hook::Voice => learn_voice(&payload.json(), me),
         Hook::Typing | Hook::History => {},
      }
   }

   fn discord_request(_tag: Hook, request: Request, _body: &Body) -> RequestVerdict {
      let Some(channel) = request.channel else {
         return RequestVerdict::Keep;
      };
      let options = Options::load();
      let rules = Rules {
         voice:        options.voice,
         server_secs:  secs(options.server),
         private_secs: secs(options.private),
      };
      if STATE.with_borrow(|state| state.seen.allows(channel, now(), rules)) {
         RequestVerdict::Keep
      } else {
         RequestVerdict::Drop
      }
   }

   async fn discord_rewrite_response(
      _tag: Hook,
      request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      let (Some(channel), Some(me)) = (request.channel, current_user()) else {
         return None;
      };
      if !(200..300).contains(&status) {
         return None;
      }
      let newest = body
         .messages()
         .iter()
         .filter(|message| message.author().and_then(|author| author.id()) == Some(me))
         .filter_map(|message| message.id())
         .max();
      if let Some(message) = newest {
         STATE.with_borrow_mut(|state| state.seen.spoke(channel, logic::sent_ms(message)));
      }
      None
   }
}
