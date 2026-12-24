//! Valid Reply: loads reply previews Discord could not show.
//!
//! Ported from Vencord's ValidReply. A reply whose referenced message has not
//! loaded shows "Message could not be loaded" where its preview belongs. This
//! fetches that referenced message and feeds the reply back with the preview
//! filled in. The original waits for a hover over the broken preview; here the
//! fix runs as replies arrive and as history loads, which covers the hover
//! case too. Everything stays on this device: the fetch is a normal read and
//! the filled-in copy is fed only to this client.

mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
      get,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::{
      defer,
      now,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      intercept,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "fixOnLoad",
      title = "Fix as messages load",
      description = "Fill in missing reply previews when replies arrive or history loads",
      default = true
   )]
   fix: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Fetch,
   MessagesGet,
}

struct Pending {
   channel:    u64,
   reference:  u64,
   reply_text: String,
}

#[derive(Default)]
struct State {
   guard:    logic::FetchGuard,
   pending:  HashMap<u64, Pending>,
   hooks:    Vec<Subscription>,
   watchers: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   /// Response fills inside response fills stay off: our own fetch reads as a
   /// loaded message too, and only the outermost page fills its previews.
   static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// The referenced message a reply still needs, as (channel, message). A loaded
/// preview always carries the referenced message's timestamp; a stub does not.
fn stub_of(json: &Value) -> Option<(u64, u64)> {
   let own = json.get("id")?.unsigned()?;
   let reference = json.get("message_reference")?;
   let wanted = reference.get("message_id")?.unsigned()?;
   if wanted == own {
      return None;
   }
   if let Some(shown) = json.get("referenced_message") {
      let loaded = shown.get("timestamp").is_some()
         && shown.get("id").and_then(|id| id.unsigned()).is_none_or(|id| id == wanted);
      if loaded {
         return None;
      }
   }
   let channel = reference
      .get("channel_id")
      .and_then(|channel| channel.unsigned())
      .or_else(|| json.get("channel_id")?.unsigned())?;
   Some((channel, wanted))
}

/// Fetches one message by id. None when Discord answers anything else, which
/// includes "that message is gone".
async fn fetch_message(channel: u64, id: u64) -> Option<Value> {
   let path = format!("/channels/{channel}/messages/{id}");
   let response = get(path).await.ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   let json = Value::parse(&response.body)?;
   (json.get("id")?.unsigned()? == id).then_some(json)
}

/// Collects (message, channel, referenced) for every stub reply in `value`.
fn find_stubs(value: &Value, wanted: &mut Vec<(u64, u64, u64)>) {
   match value.kind() {
      Kind::Object => {
         if let Some((channel, reference)) = stub_of(value)
            && let Some(id) = value.get("id").and_then(|id| id.unsigned())
         {
            wanted.push((id, channel, reference));
         }
         for (_key, child) in value.entries() {
            find_stubs(&child, wanted);
         }
      },
      Kind::Array => {
         for item in value.items() {
            find_stubs(&item, wanted);
         }
      },
      _ => {},
   }
}

/// Puts `fetched` (as JSON text) into the referenced_message of the message
/// with `id`. True when found and changed.
fn set_reference(value: &Value, id: u64, fetched: &str) -> bool {
   match value.kind() {
      Kind::Object => {
         if value.get("id").and_then(|own| own.unsigned()) == Some(id) {
            return value.set("referenced_message", fetched);
         }
         for (key, child) in value.entries() {
            if set_reference(&child, id, fetched) {
               return value.set(&key, &child.to_text());
            }
         }
         false
      },
      Kind::Array => {
         for item in value.items() {
            if set_reference(&item, id, fetched) {
               return true;
            }
         }
         false
      },
      _ => false,
   }
}

/// Rebuilds an array body after in-place edits of its items.
fn array_text(items: &[Value]) -> String {
   let texts: Vec<String> = items.iter().map(Value::to_text).collect();
   format!("[{}]", texts.join(","))
}

struct ValidReply;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [rewrite, discord_write, discord_read],
   description: "Loads reply previews Discord could not show, instead of \"Message could not be loaded\"",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ValidReply {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hooks = vec![
         intercept(Hook::MessagesGet.into(), Event::MessageCreate.name(), all).map_err(|err| format!("{err:?}"))?,
      ];
      let get_route = |endpoint: Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let watchers = vec![
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Messages)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Message)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Search)),
         intercept_responses(Hook::MessagesGet.into(), &get_route(Api::Pins)),
      ];
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.watchers = watchers;
      });
      Ok(())
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      if !Options::load().fix {
         return rewrite_handler::Verdict::Keep;
      }
      let (Some(id), json) = (payload.id(), payload.json()) else {
         return rewrite_handler::Verdict::Keep;
      };
      let Some((channel, reference)) = stub_of(&json) else {
         return rewrite_handler::Verdict::Keep;
      };
      STATE.with_borrow_mut(|state| {
         state.pending.insert(
            id,
            Pending {
               channel,
               reference,
               reply_text: json.to_text(),
            },
         );
      });
      defer(Hook::Fetch.into(), id);
      rewrite_handler::Verdict::Keep
   }

   async fn deferred(tag: Hook, id: u64) {
      if tag != Hook::Fetch {
         return;
      }
      let Some(pending) = STATE.with_borrow_mut(|state| state.pending.remove(&id)) else {
         return;
      };
      let key = logic::fetch_key(pending.channel, pending.reference);
      let begun = STATE.with_borrow_mut(|state| state.guard.begin(&key, now()));
      if !begun {
         return;
      }
      let fetched = fetch_message(pending.channel, pending.reference).await;
      let ok = fetched.is_some();
      STATE.with_borrow_mut(|state| state.guard.finish(&key, now(), ok));
      let Some(fetched) = fetched else { return };
      let Some(reply) = Value::parse(&pending.reply_text) else { return };
      if reply.set("referenced_message", &fetched.to_text())
         && let Err(err) = enqueue("MESSAGE_UPDATE", &reply.to_text())
      {
         write(Level::Warn, &format!("Valid Reply: redraw failed: {err:?}"));
      }
   }

   async fn discord_rewrite_response(
      _tag: Hook,
      _request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if !Options::load().fix || !(200..300).contains(&status) || DEPTH.get() > 0 {
         return None;
      }
      let root = Value::parse(&body.text()?)?;
      let mut wanted: Vec<(u64, u64, u64)> = Vec::new();
      find_stubs(&root, &mut wanted);
      if wanted.is_empty() {
         return None;
      }
      let mut changed = false;
      let mut fetched_count = 0usize;
      for (id, channel, reference) in wanted {
         if fetched_count >= logic::PAGE_FETCHES {
            break;
         }
         let key = logic::fetch_key(channel, reference);
         let begun = STATE.with_borrow_mut(|state| state.guard.begin(&key, now()));
         if !begun {
            continue;
         }
         fetched_count += 1;
         DEPTH.set(DEPTH.get() + 1);
         let fetched = fetch_message(channel, reference).await;
         DEPTH.set(DEPTH.get() - 1);
         let ok = fetched.is_some();
         STATE.with_borrow_mut(|state| state.guard.finish(&key, now(), ok));
         let Some(fetched) = fetched else { continue };
         let text = fetched.to_text();
         changed |= match root.kind() {
            Kind::Array => {
               let items = root.items();
               let mut any = false;
               for item in &items {
                  any |= set_reference(item, id, &text);
               }
               any
            },
            _ => set_reference(&root, id, &text),
         };
      }
      if !changed {
         return None;
      }
      let body = match root.kind() {
         Kind::Array => array_text(&root.items()),
         _ => root.to_text(),
      };
      Some(Response { status, body })
   }
}
