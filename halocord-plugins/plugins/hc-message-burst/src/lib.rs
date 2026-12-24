mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use logic::{
   Last,
   Outgoing,
   Rules,
};
use sunbird::plugin::{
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
      current_user,
      defer,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::enqueue,
   ui::toast,
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "timePeriod",
      title = "Join window (seconds)",
      description = "A message sent this soon after your last one is added to it. 0 turns joining \
                     off; at most 3600",
      default = 3.0
   )]
   time_period:                  f64,
   #[setting(
      key = "shouldMergeWithAttachment",
      title = "Join onto messages with files",
      description = "Also add text to your last message when it has a file",
      default = false
   )]
   should_merge_with_attachment: bool,
   #[setting(
      key = "useSpace",
      title = "Join with a space",
      description = "Put a space between the parts instead of a new line",
      default = false
   )]
   use_space:                    bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Merge,
   Create,
   Update,
   Delete,
}

/// The most channels remembered; past it the list starts again.
const MAX_CHANNELS: usize = 500;
/// The most of our own fallback sends remembered.
const MAX_NONCES: usize = 64;

/// A join waiting to be sent.
struct Pending {
   message: u64,
   content: String,
   /// What was typed, sent on its own if the join fails.
   typed:   String,
}

#[derive(Default)]
struct State {
   last:      HashMap<u64, Last>,
   pending:   HashMap<u64, Vec<Pending>>,
   ours:      HashSet<String>,
   intercept: Option<Interceptor>,
   hooks:     Vec<Subscription>,
   /// Nonces of sends this plugin stopped, so the failed copy can be taken off.
   dropped:   HashSet<String>,
   /// Channel to the time a stopped send may still draw its failure notice.
   quiet:     HashMap<u64, u64>,
   /// Text of stopped sends, so the failed copy can be matched without a nonce.
   recent:    Vec<(u64, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn rules() -> Rules {
   let options = Options::load();
   Rules {
      window_s:         logic::whole(options.time_period, 0, logic::MAX_WINDOW_S),
      with_attachments: options.should_merge_with_attachment,
      space:            options.use_space,
   }
}

fn id_of(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn has_items(json: &Value, key: &str) -> bool {
   json.get(key).is_some_and(|list| !list.items().is_empty())
}

/// Reads what is going out and its nonce.
fn outgoing(json: &Value) -> (Outgoing, Option<String>) {
   let content = json.get("content").and_then(|content| content.text()).unwrap_or_default();
   let extras = json.get("message_reference").is_some_and(|reference| reference.get("message_id").is_some())
      || has_items(json, "attachments")
      || has_items(json, "sticker_ids")
      || json.get("poll").is_some_and(|poll| poll.get("question").is_some())
      || json.get("tts").and_then(|tts| tts.boolean()) == Some(true);
   let nonce = json.get("nonce").and_then(|nonce| nonce.text().or_else(|| nonce.unsigned().map(|n| n.to_string())));
   (Outgoing { content, extras }, nonce)
}

fn remember(channel: u64, last: Last) {
   STATE.with_borrow_mut(|state| {
      if state.last.len() >= MAX_CHANNELS && !state.last.contains_key(&channel) {
         state.last.clear();
      }
      state.last.insert(channel, last);
   });
}

async fn edit(channel: u64, message: u64, content: &str) -> bool {
   let request = Write {
      method: WriteMethod::Patch,
      path:   format!("/channels/{channel}/messages/{message}"),
      body:   Some(logic::edit_body(content)),
   };
   matches!(send(request).await, Ok(response) if (200..300).contains(&response.status))
}

/// Sends what was typed on its own, so a failed join never loses it.
async fn send_alone(channel: u64, typed: &str) {
   let nonce = now();
   STATE.with_borrow_mut(|state| {
      if state.ours.len() >= MAX_NONCES {
         state.ours.clear();
      }
      state.ours.insert(nonce.to_string());
   });
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::send_body(typed, nonce)),
   };
   if !matches!(send(request).await, Ok(response) if (200..300).contains(&response.status)) {
      write(Level::Warn, "message-burst: the message could not be sent on its own either");
      toast("Message Burst couldn't send your message");
   }
}

struct MessageBurst;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_write, rewrite],
   enabled: false,
   warning: "Edits your last message instead of sending a new one",
   description: "Adds a message you send within a few seconds of your last one to that message, so a burst of lines becomes one message",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for MessageBurst {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hooks = vec![
         subscribe(Hook::Create.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::Update.into(), Event::MessageUpdate.name(), all)?,
         subscribe(Hook::Delete.into(), Event::MessageDelete.name(), all)?,
      ];
      let intercept = intercept_requests(Hook::Send.into(), &Route {
         method:   Some(Method::Post),
         endpoint: Api::Messages.into(),
      });
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.intercept = Some(intercept);
      });
      Ok(())
   }

   fn discord_request(_tag: Hook, request: Request, body: &Body) -> RequestVerdict {
      let (Some(channel), Some(json)) = (request.channel, body.json()) else {
         return RequestVerdict::Keep;
      };
      let (next, nonce) = outgoing(&json);
      let now = now();
      let rules = rules();
      STATE.with_borrow_mut(|state| {
         if nonce.as_ref().is_some_and(|nonce| state.ours.remove(nonce)) {
            return RequestVerdict::Keep;
         }
         let Some(last) = state.last.get_mut(&channel) else {
            return RequestVerdict::Keep;
         };
         let Some(joined) = logic::merge(last, &next, now, rules) else {
            return RequestVerdict::Keep;
         };
         // Change the remembered text now, so a quick third line joins onto both.
         last.content.clone_from(&joined);
         let message = last.id;
         state.pending.entry(channel).or_default().push(Pending {
            message,
            content: joined,
            typed: next.content.clone(),
         });
         if let Some(nonce) = nonce {
            if state.dropped.len() >= MAX_NONCES {
               state.dropped.clear();
            }
            state.dropped.insert(nonce.clone());
            // The pending row uses this nonce as its id. Ask the client to drop it
            // before the failed-send notice is drawn.
            if let Ok(id) = nonce.parse::<u64>() {
               let _ = enqueue(
                  Event::MessageDelete.name(),
                  &format!("{{\"id\":\"{id}\",\"channel_id\":\"{channel}\"}}"),
               );
            }
         }
         state.quiet.insert(channel, now.saturating_add(8_000));
         if state.recent.len() >= MAX_NONCES {
            state.recent.clear();
         }
         state.recent.push((channel, next.content));
         defer(Hook::Merge.into(), channel);
         RequestVerdict::Drop
      })
   }

   async fn deferred(_tag: Hook, channel: u64) {
      let Some(queue) = STATE.with_borrow_mut(|state| state.pending.remove(&channel)) else {
         return;
      };
      // Only the newest join per message needs sending; it holds every earlier line.
      let mut newest: Vec<&Pending> = Vec::new();
      for pending in queue.iter().rev() {
         if !newest.iter().any(|seen| seen.message == pending.message) {
            newest.push(pending);
         }
      }
      for pending in newest {
         if !edit(channel, pending.message, &pending.content).await {
            write(Level::Warn, "message-burst: the join failed, sending the message on its own");
            for typed in queue.iter().filter(|each| each.message == pending.message) {
               send_alone(channel, &typed.typed).await;
            }
         }
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let (Some(id), Some(channel)) = (payload.id(), payload.channel()) else {
         return;
      };
      let json = payload.json();
      match tag {
         Hook::Create => {
            let content = payload.content().unwrap_or_default();
            let nonce = json.get("nonce").and_then(|nonce| {
               nonce.text().or_else(|| nonce.unsigned().map(|n| n.to_string()))
            });
            let mine = current_user().is_some() && payload.author() == current_user();
            // Stopping the send still lets Discord draw the line in red and add Clyde's
            // "could not be delivered" notice. Take both off. The joined message stays.
            let hide = STATE.with_borrow(|state| {
               let by_nonce = nonce.as_ref().is_some_and(|nonce| state.dropped.contains(nonce));
               let quiet = state.quiet.get(&channel).is_some_and(|until| now() <= *until);
               let typed = state.recent.iter().any(|(at, text)| *at == channel && text == &content);
               let notice = content.contains("could not be delivered");
               let other = state.last.get(&channel).is_none_or(|last| last.id != id);
               by_nonce || (quiet && notice) || (quiet && mine && typed && other)
            });
            if hide {
               let _ = enqueue(
                  Event::MessageDelete.name(),
                  &format!("{{\"id\":\"{id}\",\"channel_id\":\"{channel}\"}}"),
               );
               STATE.with_borrow_mut(|state| {
                  if let Some(nonce) = nonce {
                     state.dropped.remove(&nonce);
                  }
               });
               return;
            }
            remember(channel, Last {
               id,
               mine,
               content,
               attachments: has_items(&json, "attachments"),
               kind: json.get("type").as_ref().and_then(id_of).unwrap_or(0),
            });
         },
         Hook::Update => {
            let Some(content) = payload.content() else {
               return;
            };
            STATE.with_borrow_mut(|state| {
               if let Some(last) = state.last.get_mut(&channel)
                  && last.id == id
                  && !state.pending.contains_key(&channel)
               {
                  last.content = content;
               }
            });
         },
         Hook::Delete => {
            STATE.with_borrow_mut(|state| {
               if state.last.get(&channel).is_some_and(|last| last.id == id) {
                  state.last.remove(&channel);
               }
            });
         },
         Hook::Send | Hook::Merge => {},
      }
   }
}
