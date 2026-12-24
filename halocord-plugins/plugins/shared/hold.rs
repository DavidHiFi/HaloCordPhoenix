//! Holds an outgoing message while a plugin works on its text, then sends it with the reply,
//! files and stickers it had. Include it with `#[path = "../../shared/hold.rs"] mod hold;`.
//!
//! Needs the `gateway`, `discord_write` and `rewrite` grants, and `hcs-logic`. The plugin calls
//! `start` in `init`, `hold` in `discord_request`, `drain` in `deferred` and `created` in
//! `gateway_event`. A plugin that keeps the message itself uses `swallow` in place of `hold` and
//! `drain`.
#![allow(dead_code, reason = "each plugin uses its own share of these")]

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use hcs_logic::json::string;
use sunbird_sdk::{
   Api,
   Event,
};

use crate::{
   exports::sunbird::plugin::discord_write_handler::RequestVerdict,
   sunbird::plugin::{
      discord::{
         Interceptor,
         Method,
         Request,
         Route,
      },
      discord_write::{
         Write,
         WriteMethod,
         intercept_requests,
         send,
      },
      entities::Body,
      gateway::{
         Filter,
         Payload,
         Subscription,
         subscribe,
      },
      host::{
         defer,
         now,
      },
      json::Value,
      log::{
         Level,
         write,
      },
      rewrite::enqueue,
      ui::{
         current_place,
         insert_composer,
         notify,
      },
   },
};

/// How long the failure notice for a held message may take to appear.
const QUIET_MS: u64 = 8_000;
/// The most nonces remembered.
const MAX_NONCES: usize = 64;
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

struct Held {
   channel: u64,
   text:    String,
   body:    String,
   /// False for a message held only so it can't overtake an earlier one.
   work:    bool,
}

#[derive(Default)]
struct State {
   queue:   VecDeque<Held>,
   /// The channel of the message being worked on.
   working: Option<u64>,
   dropped: HashSet<String>,
   quiet:   HashMap<u64, u64>,
   last:    u64,
   _hooks:  Option<(Interceptor, Subscription)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn nonce_of(json: &Value) -> Option<String> {
   let nonce = json.get("nonce")?;
   nonce.text().or_else(|| nonce.unsigned().map(|id| id.to_string()))
}

/// Takes a row off this device's chat.
pub fn take_off(channel: u64, id: u64) {
   let gone = format!("{{\"id\":\"{id}\",\"channel_id\":\"{channel}\"}}");
   if let Err(err) = enqueue(Event::MessageDelete.name(), &gone) {
      write(Level::Info, &format!("a held message's old row stays: {}", err.name()));
   }
}

/// Watches outgoing messages under `request` and new ones under `create`.
pub fn start(request: u32, create: u32) -> Result<(), String> {
   let all = Filter {
      channel: None,
      guild:   None,
      author:  None,
   };
   let created = subscribe(create, Event::MessageCreate.name(), all)
      .map_err(|err| err.name().to_owned())?;
   let route = Route {
      method:   Some(Method::Post),
      endpoint: Api::Messages.into(),
   };
   let sends = intercept_requests(request, &route);
   STATE.with_borrow_mut(|state| state._hooks = Some((sends, created)));
   Ok(())
}

/// Holds the message when `wanted` says its text needs work, or when an earlier one in the same
/// channel is still held. `drain` then runs from `deferred` under `tag`.
pub fn hold(
   request: &Request,
   body: &Body,
   tag: u32,
   wanted: impl FnOnce(&str) -> bool,
) -> RequestVerdict {
   let (Some(channel), Some(json)) = (request.channel, body.json()) else {
      return RequestVerdict::Keep;
   };
   let text = json.get("content").and_then(|content| content.text()).unwrap_or_default();
   let work = wanted(&text);
   let held = STATE.with_borrow_mut(|state| {
      let behind = state.working == Some(channel)
         || state.queue.iter().any(|held| held.channel == channel);
      if !work && !behind {
         return false;
      }
      state.queue.push_back(Held {
         channel,
         text,
         body: json.to_text(),
         work,
      });
      true
   });
   if !held {
      return RequestVerdict::Keep;
   }
   swallow(channel, &json);
   defer(tag, channel);
   RequestVerdict::Drop
}

/// Remembers a message that is about to be dropped, so nothing of it shows as failed. Answer its
/// request with `RequestVerdict::Drop` after this.
pub fn swallow(channel: u64, json: &Value) {
   let nonce = nonce_of(json);
   STATE.with_borrow_mut(|state| {
      state.quiet.insert(channel, now().saturating_add(QUIET_MS));
      if let Some(nonce) = &nonce {
         if state.dropped.len() >= MAX_NONCES {
            state.dropped.clear();
         }
         state.dropped.insert(nonce.clone());
      }
   });
   // The row Discord drew at once has the nonce as its id.
   if let Some(id) = nonce.and_then(|nonce| nonce.parse().ok()) {
      take_off(channel, id);
   }
}

/// Sends every held message in order. `work` turns a message's text into the text to send, or
/// none to send it as typed.
pub async fn drain(work: impl AsyncFn(&str) -> Option<String>) {
   loop {
      let next = STATE.with_borrow_mut(|state| {
         if state.working.is_some() {
            return None;
         }
         let held = state.queue.pop_front()?;
         state.working = Some(held.channel);
         Some(held)
      });
      let Some(held) = next else {
         return;
      };
      let text = if held.work { work(&held.text).await } else { None };
      if let Err(err) = post(&held, text.as_deref()).await {
         write(Level::Warn, &format!("a held message was not sent: {err}"));
         give_back(&held);
      }
      STATE.with_borrow_mut(|state| state.working = None);
   }
}

async fn post(held: &Held, text: Option<&str>) -> Result<(), String> {
   let json = Value::parse(&held.body).ok_or("its body did not parse")?;
   if let Some(text) = text
      && !json.set("content", &string(text))
   {
      return Err("its text could not be set".to_owned());
   }
   // The old nonce belongs to the row that was taken off.
   let nonce = STATE.with_borrow_mut(|state| {
      let id = now().saturating_sub(DISCORD_EPOCH_MS) << 22;
      state.last = id.max(state.last + 1);
      state.last
   });
   json.set("nonce", &string(&nonce.to_string()));
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", held.channel),
      body:   Some(json.to_text()),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => Err(format!("Discord answered {}", response.status)),
      Err(err) => Err(err.name().to_owned()),
   }
}

/// Puts the typed text back in the message box, or in a notice when another channel is open.
fn give_back(held: &Held) {
   let here = current_place().channel == Some(held.channel);
   let back = here && insert_composer(&held.text).is_ok();
   let body = if back { "Your text is back in the message box." } else { held.text.as_str() };
   notify("Your message wasn't sent", Some(body), true);
}

/// Takes off the failed copy and the "could not be delivered" notice Discord draws for a message
/// that was held.
pub fn created(payload: &Payload) {
   let (Some(id), Some(channel)) = (payload.id(), payload.channel()) else {
      return;
   };
   let hide = STATE.with_borrow_mut(|state| {
      if nonce_of(&payload.json()).is_some_and(|nonce| state.dropped.remove(&nonce)) {
         return true;
      }
      let quiet = state.quiet.get(&channel).is_some_and(|until| now() <= *until);
      quiet
         && payload.content().is_some_and(|text| text.contains("could not be delivered"))
   });
   if hide {
      take_off(channel, id);
   }
}
