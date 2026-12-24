//! Who Reacted: names the people who reacted, under each reacted message.
//!
//! Ported from Vencord's WhoReacted. Reaction counts arrive with each message;
//! the people behind each emoji are fetched once (bounded queue, spaced out),
//! then their names are drawn under the message. The original draws avatars
//! beside the reaction chips and lets those avatars open profiles; Sunbird has
//! no reaction-row slot and decorations cannot be clicked
//! (new:reaction-popout-slot), so this port draws names as text and leaves the
//! clickable setting out. Super reactions (burst type) are not fetched.

mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      get,
      observe,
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
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

/// Space between reaction fetches, as the original waits between reads.
const SPACING_MS: u32 = 250;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "maxNames",
      title = "Most names per reaction",
      description = "How many people one reaction names before counting the rest, 1 to 100",
      default = 5.0
   )]
   max_names: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Loaded,
   Changed,
   Row,
   Fetch,
}

#[derive(Default)]
struct State {
   /// Message id to its reaction keys.
   reactions: HashMap<u64, Vec<String>>,
   /// (message id, key) to the fetched names.
   names:     HashMap<(u64, String), Vec<String>>,
   /// Message id to its channel, for reaction reads.
   channels:  HashMap<u64, u64>,
   /// Keys a fetch was already started for.
   requested: HashSet<(u64, String)>,
   pending:   VecDeque<(u64, u64, String)>,
   decorator: Option<Decorator>,
   hooks:     Vec<Interceptor>,
   subs:      Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(id);
      }
   });
}

/// Queues the fetches `id` still needs and starts the spaced-out loop once.
fn kick(id: u64, channel: u64, keys: &[String]) {
   let queued = STATE.with_borrow_mut(|state| {
      let mut added = false;
      for key in keys {
         let slot = (id, key.clone());
         if !state.requested.contains(&slot)
            && !state.names.contains_key(&slot)
            && state.pending.len() < logic::MOST_PENDING
         {
            state.requested.insert(slot);
            state.pending.push_back((id, channel, key.clone()));
            added = true;
         }
      }
      added
   });
   if queued {
      let generation = GENERATION.get() + 1;
      GENERATION.set(generation);
      defer(Hook::Fetch.into(), generation);
   }
}

/// Remembers one message's reaction keys from its JSON.
fn record(json: &Value) {
   let Some(id) = json.get("id").and_then(|id| id.unsigned()) else {
      return;
   };
   if let Some(channel) = json.get("channel_id").and_then(|channel| channel.unsigned()) {
      STATE.with_borrow_mut(|state| {
         state.channels.insert(id, channel);
      });
   }
   let mut keys = Vec::new();
   if let Some(reactions) = json.get("reactions")
      && reactions.kind() == Kind::Array
   {
      for reaction in reactions.items() {
         let Some(emoji) = reaction.get("emoji") else { continue };
         let Some(name) = emoji.get("name").and_then(|name| name.text()) else {
            continue;
         };
         let key = logic::key(&name, emoji.get("id").and_then(|id| id.unsigned()));
         if !keys.contains(&key) {
            keys.push(key);
         }
      }
   }
   let changed = STATE.with_borrow_mut(|state| {
      let before = state.reactions.get(&id).cloned();
      if keys.len() > logic::MOST_REACTIONS || keys.is_empty() {
         state.reactions.remove(&id);
      } else {
         state.reactions.insert(id, keys);
      }
      before != state.reactions.get(&id).cloned()
   });
   if changed {
      redraw(Some(id));
   }
}

/// Fetches the people behind one emoji and remembers their names.
async fn fetch_one(message: u64, channel: u64, key: &str) -> Vec<String> {
   let path = format!(
      "/channels/{channel}/messages/{message}/reactions/{}?limit=100&type=0",
      logic::encode_key(key)
   );
   let Ok(response) = get(path).await else {
      return Vec::new();
   };
   if !(200..300).contains(&response.status) {
      return Vec::new();
   }
   let Some(list) = Value::parse(&response.body) else {
      return Vec::new();
   };
   if list.kind() != Kind::Array {
      return Vec::new();
   }
   list.items()
      .iter()
      .filter_map(|user| {
         user.get("global_name")
            .and_then(|name| name.text())
            .filter(|name| !name.is_empty())
            .or_else(|| user.get("username").and_then(|name| name.text()))
      })
      .collect()
}

struct WhoReacted;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Names the people who reacted, under each reacted message",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WhoReacted {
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
      let decorator = decorate(Hook::Row.into(), Decoration::MessageContent.name(), -5)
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

   async fn deferred(tag: Hook, generation: u64) {
      if tag != Hook::Fetch {
         return;
      }
      loop {
         if GENERATION.get() != generation {
            return;
         }
         let job = STATE.with_borrow_mut(|state| state.pending.pop_front());
         let Some((message, channel, key)) = job else {
            return;
         };
         let names = fetch_one(message, channel, &key).await;
         // Store first: a newer loop may have taken over while this fetch
         // ran, and its requested set would otherwise never retry this one.
         if !names.is_empty() {
            STATE.with_borrow_mut(|state| {
               state.names.insert((message, key), names);
            });
            redraw(Some(message));
         }
         if GENERATION.get() != generation {
            return;
         }
         sleep(SPACING_MS).await;
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let max = if options.max_names.is_finite() {
         options.max_names.clamp(1.0, 100.0) as usize
      } else {
         5
      };
      let (keys, channel) = STATE.with_borrow(|state| {
         (state.reactions.get(&id).cloned(), state.channels.get(&id).copied())
      });
      let keys = keys?;
      let mut lines = Vec::new();
      let mut missing = Vec::new();
      for key in &keys {
         let names = STATE.with_borrow(|state| state.names.get(&(id, key.clone())).cloned());
         match names {
            Some(names) => {
               let line = logic::line(&format!(":{}:", logic::key_name(key)), &names, max);
               if !line.is_empty() {
                  lines.push(line);
               }
            },
            None => missing.push(key.clone()),
         }
      }
      if !missing.is_empty() && let Some(channel) = channel {
         kick(id, channel, &missing);
      }
      if lines.is_empty() {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text:  lines.join("\n"),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
