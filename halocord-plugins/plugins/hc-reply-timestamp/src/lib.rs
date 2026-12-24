//! Reply Timestamp: shows the time a replied-to message was sent.
//!
//! Ported from Vencord's ReplyTimestamp. The original draws the time on the
//! reply preview bar; Sunbird has no reply-preview slot
//! (new:reply-preview-hook), so this port draws the same bracketed time as a
//! line under the reply itself, with the same same-day rule. Only replies
//! whose referenced message loaded carry a time.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      observe,
   },
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::local_offset,
   json::Value,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

/// Replies remembered, newest last.
const KEPT: usize = 5000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "prefix",
      title = "Text before the time",
      description = "Shown before the time inside the brackets. Empty shows the time alone",
      default = ""
   )]
   prefix: String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Loaded,
   Changed,
   Row,
}

#[derive(Default)]
struct State {
   /// Reply id to (referenced sent ms, reply sent ms).
   times:     HashMap<u64, (u64, u64)>,
   order:     VecDeque<u64>,
   decorator: Option<Decorator>,
   hooks:     Vec<Interceptor>,
   subs:      Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(id);
      }
   });
}

/// Remembers one message's reply time from its JSON.
fn record(json: &Value) {
   let Some(id) = json.get("id").and_then(|id| id.unsigned()) else {
      return;
   };
   let Some(reference) = json.get("message_reference") else {
      return;
   };
   let Some(wanted) = reference.get("message_id").and_then(|id| id.unsigned()) else {
      return;
   };
   let Some(shown) = json.get("referenced_message") else {
      return;
   };
   let reference_ms = shown
      .get("id")
      .and_then(|id| id.unsigned())
      .filter(|shown_id| *shown_id == wanted)
      .map(logic::sent_ms)
      .or_else(|| {
         shown
            .get("timestamp")
            .and_then(|ts| ts.text())
            .and_then(|text| logic::parse_ms(&text))
      });
   let Some(reference_ms) = reference_ms else {
      return;
   };
   let pair = (reference_ms, logic::sent_ms(id));
   let changed = STATE.with_borrow_mut(|state| {
      if state.times.get(&id) == Some(&pair) {
         return false;
      }
      if state.times.insert(id, pair).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(oldest) = state.order.pop_front() {
               state.times.remove(&oldest);
            }
         }
      }
      true
   });
   if changed {
      redraw(Some(id));
   }
}

struct ReplyTimestamp;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows the time a replied-to message was sent, under the reply",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ReplyTimestamp {
   async fn init() -> Result<(), String> {
      let get_route = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get_route(sunbird_sdk::Api::Messages)),
         observe(Hook::Loaded.into(), &get_route(sunbird_sdk::Api::Message)),
      ];
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subs = vec![
         subscribe(Hook::Changed.into(), "MESSAGE_CREATE", all).map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Changed.into(), "MESSAGE_UPDATE", all).map_err(|err| format!("{err:?}"))?,
      ];
      let decorator = decorate(Hook::Row.into(), Decoration::MessageContent.name(), -6)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.decorator = Some(decorator);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw(None);
   }

   async fn discord_response(_tag: Hook, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      for message in body.messages() {
         record(&message.json());
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag == Hook::Changed {
         record(&payload.json());
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let (reference_ms, own_ms) = STATE.with_borrow(|state| state.times.get(&id).copied())?;
      let offset = i64::from(local_offset(reference_ms).unwrap_or(0));
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::line(&Options::load().prefix, reference_ms, own_ms, offset),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
