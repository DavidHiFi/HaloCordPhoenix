mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::Rng;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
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
   messages::{
      SendHook,
      hook_send,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      Completion,
      Completions,
      add_completions,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "word",
      title = "Word to swap",
      description = "Every time this appears in a message you send, it becomes a mention of a random person in the channel",
      default = "@someone"
   )]
   word:       String,
   #[setting(
      key = "includeSelf",
      title = "Can pick you",
      description = "Let the pick land on yourself, as the original did",
      default = true
   )]
   with_me:    bool,
   #[setting(
      key = "includeBots",
      title = "Can pick bots",
      description = "Let the pick land on bots, as the original did",
      default = true
   )]
   with_bots:  bool,
   #[setting(
      key = "completion",
      title = "Suggest it while typing",
      description = "Offer the word in the : suggestions, since plugins cannot add to the @ list",
      default = true
   )]
   completion: bool,
}

const SEND: u32 = 1;
/// Deferred with a channel id: learn who is there, then send what was held back.
const LATER: u32 = 2;
/// Gateway events that change who is in a server.
const MEMBERS: u32 = 3;
/// The most people kept per server or DM, and the most servers and DMs kept.
const PER_PLACE: usize = 5000;
const PLACES: usize = 64;

#[derive(Default)]
struct State {
   _send:       Option<SendHook>,
   _events:     Vec<Subscription>,
   completions: Option<Completions>,
   /// Who can be picked, by server id or, for DMs, channel id.
   pools:       HashMap<u64, Vec<u64>>,
   /// Places whose pool is out of date and is read again on the next send there.
   stale:       HashSet<u64>,
   /// Messages held back until their channel's pool is known, by channel.
   held:        HashMap<u64, (Option<u64>, String)>,
   rng:         Option<Rng>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn place_completion(options: &Options) {
   let rows = options.completion.then(|| {
      let name = options.word.trim_start_matches('@').to_owned();
      vec![Completion { name, insert: options.word.clone() }]
   });
   let completions = rows.filter(|rows| !rows[0].name.is_empty()).and_then(|rows| add_completions(&rows).ok());
   STATE.with_borrow_mut(|state| state.completions = completions);
}

fn text_of(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

/// Who can be picked in `guild`, or among `channel`'s recipients in a DM, from the client's cache.
async fn read_pool(guild: Option<u64>, channel: u64, options: &Options) -> Vec<u64> {
   let me = current_user();
   let ids: Vec<u64> = if let Some(guild) = guild {
      let prefix = format!("{guild:020}:%");
      let query = if options.with_bots {
         format!("SELECT k FROM members WHERE k LIKE ? LIMIT {PER_PLACE}")
      } else {
         format!(
            "SELECT m.k FROM members m LEFT JOIN users u ON u.k = substr(m.k, 22) WHERE m.k LIKE ? \
             AND coalesce(json_extract(CAST(u.v AS TEXT), '$.bot'), 0) = 0 LIMIT {PER_PLACE}"
         )
      };
      sql(query, vec![prefix])
         .await
         .map(|rows| {
            rows
               .rows
               .iter()
               .filter_map(|row| logic::member_user(&text_of(row.first())?))
               .collect()
         })
         .unwrap_or_default()
   } else {
      let query = "SELECT CAST(v AS TEXT) FROM channels WHERE substr(k, -20) = ? LIMIT 1".to_owned();
      let json = sql(query, vec![format!("{channel:020}")])
         .await
         .ok()
         .and_then(|rows| text_of(rows.rows.first()?.first()))
         .and_then(|text| Value::parse(&text));
      let mut ids = Vec::new();
      if let Some(json) = json {
         for key in ["recipient_ids", "recipients"] {
            for item in json.get(key).map(|list| list.items()).unwrap_or_default() {
               let id = item
                  .text()
                  .and_then(|text| text.parse().ok())
                  .or_else(|| item.unsigned())
                  .or_else(|| item.get("id").and_then(|id| id.text()?.parse().ok()));
               ids.extend(id);
            }
         }
      }
      // A DM's recipients leave you out, and the original picked from them alone.
      ids
   };
   logic::pool(ids, me, options.with_me || guild.is_none(), PER_PLACE)
}

fn store_pool(key: u64, pool: Vec<u64>) {
   STATE.with_borrow_mut(|state| {
      if state.pools.len() >= PLACES && !state.pools.contains_key(&key) {
         let first = state.pools.keys().next().copied();
         if let Some(first) = first {
            state.pools.remove(&first);
         }
      }
      state.stale.remove(&key);
      state.pools.insert(key, pool);
   });
}

fn swap(text: &str, word: &str, pool: &[u64]) -> Option<String> {
   STATE.with_borrow_mut(|state| {
      let rng = state.rng.get_or_insert_with(|| Rng::new(now()));
      logic::replace(text, word, pool, rng)
   })
}

/// JSON text for `text` as a string.
fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

struct AtSomeone;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, messages, discord_write],
   description: "Turns @someone in a message you send into a mention of a random person in the channel",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
   warning: "Changes the messages you send: each @someone becomes a real mention that pings a random person.",
)]
impl Plugin for AtSomeone {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let events = ["GUILD_MEMBERS_CHUNK", "GUILD_MEMBER_ADD", "GUILD_MEMBER_REMOVE", Event::GuildCreate.name()]
         .into_iter()
         .filter_map(|event| subscribe(MEMBERS, event, all).ok())
         .collect();
      STATE.with_borrow_mut(|state| {
         state._send = Some(hook_send(SEND));
         state._events = events;
      });
      place_completion(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Word | OptionsKey::Completion => place_completion(&settings),
         OptionsKey::WithMe | OptionsKey::WithBots => STATE.with_borrow_mut(|state| state.pools.clear()),
      }
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let options = Options::load();
      if !logic::wants(&text, &options.word) {
         return Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      let key = place.guild.unwrap_or(channel);
      let (pool, stale) = STATE.with_borrow(|state| (state.pools.get(&key).cloned(), state.stale.contains(&key)));
      match pool {
         Some(pool) if !pool.is_empty() => {
            if stale {
               defer(LATER, channel);
            }
            swap(&text, &options.word, &pool).map_or(Verdict::Keep, Verdict::Replace)
         },
         _ => {
            // Nobody is known here yet: hold the message, learn who is here, then send it.
            STATE.with_borrow_mut(|state| {
               if state.held.len() < PLACES {
                  state.held.insert(channel, (place.guild, text));
               }
            });
            defer(LATER, channel);
            Verdict::Drop
         },
      }
   }

   async fn deferred(tag: u32, channel: u64) {
      if tag != LATER {
         return;
      }
      let options = Options::load();
      let held = STATE.with_borrow_mut(|state| state.held.remove(&channel));
      let guild = held.as_ref().and_then(|(guild, _)| *guild);
      let guild = match guild {
         Some(guild) => Some(guild),
         None => {
            // A refresh for a pool that is out of date: its key is the server, found from the channel.
            let query = "SELECT CAST(v AS TEXT) FROM channels WHERE substr(k, -20) = ? LIMIT 1".to_owned();
            sql(query, vec![format!("{channel:020}")])
               .await
               .ok()
               .and_then(|rows| text_of(rows.rows.first()?.first()))
               .and_then(|text| Value::parse(&text))
               .and_then(|json| json.get("guild_id")?.text()?.parse().ok())
         },
      };
      let pool = read_pool(guild, channel, &options).await;
      let key = guild.unwrap_or(channel);
      store_pool(key, pool.clone());
      let Some((_, text)) = held else {
         return;
      };
      let Some(swapped) = swap(&text, &options.word, &pool) else {
         toast("AtSomeone: nobody here to pick yet, so the message was not sent");
         return;
      };
      let body = format!("{{\"content\":{}}}", json_string(&swapped));
      let write = Write { method: WriteMethod::Post, path: format!("/channels/{channel}/messages"), body: Some(body) };
      match send(write).await {
         Ok(response) if response.status < 300 => {},
         Ok(response) => toast(&format!("AtSomeone: Discord refused the message ({})", response.status)),
         Err(err) => toast(&format!("AtSomeone: could not send ({})", err.name())),
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      if let Some(guild) = payload.guild() {
         STATE.with_borrow_mut(|state| {
            if state.pools.contains_key(&guild) {
               state.stale.insert(guild);
            }
         });
      }
   }
}
