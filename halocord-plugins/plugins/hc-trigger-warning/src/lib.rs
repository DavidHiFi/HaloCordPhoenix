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
   rewrite::intercept,
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "spoilerFilenames",
      title = "Words in file names",
      description = "A file whose name holds any of these goes under a spoiler. Separate them with commas",
      default = ""
   )]
   names:     String,
   #[setting(
      key = "spoilerLinks",
      title = "Words in links",
      description = "A link embed whose address holds any of these goes under a spoiler. Separate them with commas",
      default = ""
   )]
   links:     String,
   #[setting(
      key = "gifSpoilersOnly",
      title = "Only GIF links",
      description = "Spoiler a matching link only when Discord shows it as a GIF",
      default = true
   )]
   gifs_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MessageCreate,
   MessageUpdate,
   History,
   Sent,
   Pins,
   Search,
}

#[derive(Default)]
struct State {
   names:     Vec<String>,
   links:     Vec<String>,
   gifs_only: bool,
   hooks:     Vec<Subscription>,
   responses: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn learn(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.names = logic::list(&options.names);
      state.links = logic::list(&options.links);
      state.gifs_only = options.gifs_only;
   });
}

fn spoil_files(message: &Message, names: &[String]) {
   for attachment in message.attachments() {
      let name = attachment.filename().unwrap_or_default();
      let flags = attachment.flags();
      if logic::hit(&name, names) && !flags.contains(AttachmentFlags::IS_SPOILER) {
         let _ = attachment.set_flags(flags | AttachmentFlags::IS_SPOILER);
      }
   }
}

fn spoil_links(message: &Message, links: &[String], gifs_only: bool) {
   let found: Vec<String> = message
      .embeds()
      .iter()
      .filter_map(|embed| {
         let url = embed.url()?;
         let kind = embed.kind().unwrap_or_default();
         logic::link_hit(&url, &kind, links, gifs_only).then_some(url)
      })
      .collect();
   if found.is_empty() {
      return;
   }
   let content = message.content().unwrap_or_default();
   if let Some(text) = logic::spoil(&content, &found) {
      let _ = message.set_content(&text);
   }
}

fn apply_one(message: &Message, names: &[String], links: &[String], gifs_only: bool) {
   if !names.is_empty() {
      spoil_files(message, names);
   }
   if !links.is_empty() {
      spoil_links(message, links, gifs_only);
   }
}

fn apply(message: &Message) {
   let (names, links, gifs_only) =
      STATE.with_borrow(|state| (state.names.clone(), state.links.clone(), state.gifs_only));
   if names.is_empty() && links.is_empty() {
      return;
   }
   apply_one(message, &names, &links, gifs_only);
   if let Some(referenced) = message.referenced() {
      apply_one(&referenced, &names, &links, gifs_only);
   }
   for snapshot in message.snapshots() {
      apply_one(&snapshot, &names, &links, gifs_only);
   }
}

struct TriggerWarning;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_write],
   description: "Puts files and GIF links that match words you list under a spoiler",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for TriggerWarning {
   async fn init() -> Result<(), String> {
      learn(&Options::load());
      let all = Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         intercept(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)
            .map_err(gateway)?,
         intercept(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all)
            .map_err(gateway)?,
      ];
      let route =
         |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let responses = vec![
         intercept_responses(Hook::History.into(), &route(Some(Method::Get), Api::Messages)),
         intercept_responses(Hook::Sent.into(), &route(Some(Method::Post), Api::Messages)),
         intercept_responses(Hook::Pins.into(), &route(Some(Method::Get), Api::Pins)),
         intercept_responses(Hook::Search.into(), &route(None, Api::Search)),
      ];
      STATE.with_borrow_mut(|state| {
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

   async fn discord_rewrite_response(
      _tag: Hook,
      _request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            apply(&message);
         }
      }
      None
   }
}
