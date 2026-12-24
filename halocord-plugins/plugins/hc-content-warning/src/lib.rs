mod logic;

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
      AttachmentFlags,
      Body,
      Message,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   rewrite::intercept,
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "flagged",
      title = "Flagged words",
      description = "One word or phrase per line. A message holding any of them is hidden under a spoiler until you click it",
      default = "",
      multiline
   )]
   flagged:     String,
   #[setting(
      key = "ignoreCase",
      title = "Ignore capitals",
      description = "Match words whatever their capitals. The original matches capitals exactly",
      default = false
   )]
   ignore_case: bool,
   #[setting(
      key = "hideAttachments",
      title = "Hide attachments too",
      description = "Put the message's pictures and files under a spoiler as well, like the original's blur over the whole message",
      default = true
   )]
   attachments: bool,
   #[setting(
      key = "ignoreOwn",
      title = "Leave your own messages alone",
      description = "Never hide messages you sent",
      default = false
   )]
   ignore_own:  bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MessageCreate,
   MessageUpdate,
   History,
   Sent,
   Pins,
   Search,
   Edited,
}

#[derive(Default)]
struct State {
   words:     Vec<String>,
   me:        Option<u64>,
   hooks:     Vec<Subscription>,
   responses: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn hide(message: &Message, options: &Options) -> bool {
   let (words, me) = STATE.with_borrow(|state| (state.words.clone(), state.me));
   if words.is_empty() {
      return false;
   }
   if options.ignore_own && me.is_some() && message.author().and_then(|author| author.id()) == me {
      return false;
   }
   let content = message.content().unwrap_or_default();
   if !logic::triggered(&content, &words, options.ignore_case) {
      return false;
   }
   let mut changed = logic::cover(&content).is_some_and(|covered| message.set_content(&covered).is_ok());
   if options.attachments {
      for attachment in message.attachments() {
         let flags = attachment.flags();
         if !flags.contains(AttachmentFlags::IS_SPOILER) && attachment.set_flags(flags | AttachmentFlags::IS_SPOILER).is_ok() {
            changed = true;
         }
      }
   }
   changed
}

fn apply(message: &Message) {
   let options = Options::load();
   hide(message, &options);
   if let Some(referenced) = message.referenced() {
      hide(&referenced, &options);
   }
   for snapshot in message.snapshots() {
      hide(&snapshot, &options);
   }
}

fn learn(options: &Options) {
   STATE.with_borrow_mut(|state| state.words = logic::words(&options.flagged));
}

struct ContentWarning;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_write],
   description: "Hides messages that hold words you pick under a spoiler until you click them",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for ContentWarning {
   async fn init() -> Result<(), String> {
      learn(&Options::load());
      let all = Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         intercept(Hook::MessageCreate.into(), Event::MessageCreate.name(), all).map_err(gateway)?,
         intercept(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all).map_err(gateway)?,
      ];
      let route = |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let responses = vec![
         intercept_responses(Hook::History.into(), &route(Some(Method::Get), Api::Messages)),
         intercept_responses(Hook::Sent.into(), &route(Some(Method::Post), Api::Messages)),
         intercept_responses(Hook::Pins.into(), &route(Some(Method::Get), Api::Pins)),
         intercept_responses(Hook::Search.into(), &route(None, Api::Search)),
         intercept_responses(Hook::Edited.into(), &route(Some(Method::Patch), Api::Message)),
      ];
      STATE.with_borrow_mut(|state| {
         state.me = current_user();
         state.hooks = hooks;
         state.responses = responses;
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      learn(&settings);
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> Verdict {
      if let Some(message) = payload.message() {
         apply(&message);
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: Hook, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            apply(&message);
         }
      }
      None
   }
}
