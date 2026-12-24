//! Fix Codeblock Gap (Vencord's FixCodeblockGap): the line break that follows a code block is part
//! of the block, so the text below sits right under it. The change is only in what you see.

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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Live,
   Loaded,
}

thread_local! {
   static HOOKS: RefCell<(Vec<Subscription>, Vec<Interceptor>)> =
      const { RefCell::new((Vec::new(), Vec::new())) };
}

fn close(message: &Message) {
   let Some(content) = message.content() else {
      return;
   };
   if let Some(closed) = logic::close_gaps(&content) {
      let _ = message.set_content(&closed);
   }
}

fn apply(message: &Message) {
   close(message);
   if let Some(referenced) = message.referenced() {
      close(&referenced);
   }
   for snapshot in message.snapshots() {
      close(&snapshot);
   }
}

struct FixCodeblockGap;

#[sunbird_sdk::plugin(
   grants: [rewrite, discord_write],
   enabled: false,
   description: "Removes the gap between codeblocks and text below it",
   version: "0.1.1",
   author: "HaloCord (from Vencord's FixCodeblockGap by Grzesiek11)",
   tags: Hook,
)]
impl Plugin for FixCodeblockGap {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let mut live = Vec::new();
      for event in [Event::MessageCreate, Event::MessageUpdate] {
         let hook = intercept(Hook::Live.into(), event.name(), all);
         live.push(hook.map_err(|err| err.name().to_owned())?);
      }
      let loaded = [
         (Some(Method::Get), Api::Messages),
         (Some(Method::Post), Api::Messages),
         (Some(Method::Get), Api::Pins),
         (None, Api::Search),
         (Some(Method::Patch), Api::Message),
      ]
      .into_iter()
      .map(|(method, endpoint)| {
         let route = Route { method, endpoint: endpoint.into() };
         intercept_responses(Hook::Loaded.into(), &route)
      })
      .collect();
      HOOKS.set((live, loaded));
      Ok(())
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
