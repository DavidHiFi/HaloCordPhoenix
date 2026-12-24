mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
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
   host::defer,
   json::Value,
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
      key = "maxMembers",
      title = "Member limit",
      description = "Hide messages with an invite to a server that has at least this many members. 0 turns hiding off",
      default = 1000.0
   )]
   max:     f64,
   #[setting(key = "checkEmbeds", title = "Check link previews", description = "Also look for invites in link previews and embeds", default = true)]
   embeds:  bool,
   #[setting(
      key = "lookups",
      title = "Lookups per page",
      description = "Most new invites looked up when older messages load, from 0 to 50. Invites past this stay visible",
      default = 10.0
   )]
   lookups: f64,
   #[setting(
      key = "allowed",
      title = "Never hide",
      description = "Invite codes or server ids whose invites always stay visible, split by commas",
      default = ""
   )]
   allowed: String,
}

const LIVE: u32 = 1;
const HISTORY: u32 = 2;
const LOOKUP: u32 = 3;

/// What Discord said about one invite.
#[derive(Clone)]
struct Found {
   members: u64,
   guild:   Option<String>,
}

/// A message already on screen whose invite was still being looked up.
struct Shown {
   id:      String,
   channel: String,
   guild:   Option<String>,
   codes:   Vec<String>,
}

#[derive(Default)]
struct State {
   counts:   HashMap<String, Option<Found>>,
   queue:    VecDeque<String>,
   queued:   HashSet<String>,
   shown:    Vec<Shown>,
   _live:    Vec<Subscription>,
   _history: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn limit(options: &Options) -> Option<u64> {
   (options.max.is_finite() && options.max >= 1.0).then_some(options.max as u64)
}

/// Every invite code in a message's JSON.
fn codes_of(json: &Value, embeds: bool) -> Vec<String> {
   let mut out = Vec::new();
   if let Some(content) = json.get("content").and_then(|content| content.text()) {
      logic::codes(&content, &mut out);
   }
   if embeds && let Some(list) = json.get("embeds") {
      for embed in list.items() {
         for key in ["description", "title", "url"] {
            if let Some(text) = embed.get(key).and_then(|text| text.text()) {
               logic::codes(&text, &mut out);
            }
         }
      }
   }
   out
}

/// Whether a code is known to lead to a server at or over the limit.
fn too_big(code: &str, max: u64, allowed: &[String]) -> bool {
   if allowed.iter().any(|item| item == code) {
      return false;
   }
   STATE.with_borrow(|state| match state.counts.get(code) {
      Some(Some(found)) => found.members >= max && !found.guild.as_ref().is_some_and(|guild| allowed.contains(guild)),
      _ => false,
   })
}

fn known(code: &str) -> bool {
   STATE.with_borrow(|state| state.counts.contains_key(code))
}

async fn look_up(code: &str) {
   let found = match get(format!("/invites/{code}?with_counts=true")).await {
      Ok(response) if (200..300).contains(&response.status) => Value::parse(&response.body).and_then(|body| {
         let members = body.get("approximate_member_count").or_else(|| body.get("approximate_presence_count"))?.unsigned()?;
         let guild = body.get("guild").and_then(|guild| guild.get("id")).and_then(|id| id.text());
         Some(Found { members, guild })
      }),
      _ => None,
   };
   STATE.with_borrow_mut(|state| {
      state.counts.insert(code.to_owned(), found);
   });
}

fn text_of(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

struct InviteSizeFilter;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_read, discord_write],
   enabled: false,
   description: "Hides messages with invites to big servers, so invites to small ones are easier to spot",
   version: "0.1.0",
   author: "HaloCord (from TestCord's InviteSizeFilter by x2b)",
)]
impl Plugin for InviteSizeFilter {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let live = [Event::MessageCreate, Event::MessageUpdate]
         .into_iter()
         .map(|event| intercept(LIVE, event.name(), all).map_err(|err| err.name().to_owned()))
         .collect::<Result<Vec<_>, _>>()?;
      let history = vec![intercept_responses(HISTORY, &Route { method: Some(Method::Get), endpoint: Api::Messages.into() })];
      STATE.with_borrow_mut(|state| {
         state._live = live;
         state._history = history;
      });
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      let options = Options::load();
      let Some(max) = limit(&options) else {
         return Verdict::Keep;
      };
      let json = payload.json();
      let codes = codes_of(&json, options.embeds);
      if codes.is_empty() {
         return Verdict::Keep;
      }
      let allowed = logic::listed(&options.allowed);
      let creating = payload.event() == Event::MessageCreate.name();
      let over = codes.iter().any(|code| too_big(code, max, &allowed));
      if over && creating {
         return Verdict::Drop;
      }
      let unknown: Vec<String> = codes.iter().filter(|code| !known(code)).cloned().collect();
      if !over && unknown.is_empty() {
         return Verdict::Keep;
      }
      let (Some(id), Some(channel)) = (text_of(&json, "id"), text_of(&json, "channel_id")) else {
         return Verdict::Keep;
      };
      STATE.with_borrow_mut(|state| {
         for code in unknown {
            if state.queued.insert(code.clone()) {
               state.queue.push_back(code);
            }
         }
         state.shown.push(Shown { id, channel, guild: text_of(&json, "guild_id"), codes });
      });
      defer(LOOKUP, 0);
      Verdict::Keep
   }

   async fn deferred(_tag: u32, _id: u64) {
      while let Some(code) = STATE.with_borrow_mut(|state| state.queue.pop_front()) {
         look_up(&code).await;
         STATE.with_borrow_mut(|state| state.queued.remove(&code));
      }
      let options = Options::load();
      let allowed = logic::listed(&options.allowed);
      let shown = STATE.with_borrow_mut(|state| std::mem::take(&mut state.shown));
      let mut waiting = Vec::new();
      for message in shown {
         let over = limit(&options).is_some_and(|max| message.codes.iter().any(|code| too_big(code, max, &allowed)));
         if over {
            let _ = enqueue(Event::MessageDelete.name(), &logic::delete_json(&message.id, &message.channel, message.guild.as_deref()));
         } else if message.codes.iter().any(|code| !known(code)) {
            waiting.push(message);
         }
      }
      STATE.with_borrow_mut(|state| state.shown.extend(waiting));
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      let options = Options::load();
      let max = limit(&options)?;
      if !(200..300).contains(&status) {
         return None;
      }
      let list = body.json()?.items();
      let found: Vec<Vec<String>> = list.iter().map(|item| codes_of(item, options.embeds)).collect();
      if found.iter().all(Vec::is_empty) {
         return None;
      }
      let most = if options.lookups.is_finite() { options.lookups.clamp(0.0, 50.0) as usize } else { 10 };
      let mut asked = 0;
      for code in found.iter().flatten() {
         if asked >= most {
            break;
         }
         if !known(code) {
            look_up(code).await;
            asked += 1;
         }
      }
      let allowed = logic::listed(&options.allowed);
      let mut kept = Vec::with_capacity(list.len());
      let mut dropped = false;
      for (item, codes) in list.iter().zip(&found) {
         if codes.iter().any(|code| too_big(code, max, &allowed)) {
            dropped = true;
         } else {
            kept.push(item.to_text());
         }
      }
      dropped.then(|| Response { status, body: logic::array(&kept) })
   }
}
