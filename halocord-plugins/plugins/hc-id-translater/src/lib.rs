mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use logic::Kind;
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
   host::{
      current_user,
      defer,
      sleep,
   },
   json::Value,
   rewrite::{
      intercept,
      set_content,
   },
   stores::{
      Cell,
      sql,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "translateUserIds", title = "User ids", description = "Turn bare user ids into mentions", default = true)]
   users:    bool,
   #[setting(key = "translateChannelIds", title = "Channel ids", description = "Turn bare channel ids into channel links", default = true)]
   channels: bool,
   #[setting(key = "translateRoleIds", title = "Role ids", description = "Turn bare role ids into role mentions", default = true)]
   roles:    bool,
   #[setting(
      key = "translateMessageIds",
      title = "Message ids",
      description = "Turn bare message ids into jump links, for messages the client has seen",
      default = false
   )]
   messages: bool,
   #[setting(key = "translateOwnMessages", title = "In your own messages", description = "Also change ids in messages you sent", default = false)]
   own:      bool,
   #[setting(key = "minIdLength", title = "Shortest id", description = "Fewest digits a number needs to count as an id", default = 17.0)]
   min:      f64,
   #[setting(key = "maxIdLength", title = "Longest id", description = "Most digits a number can have and still count as an id", default = 19.0)]
   max:      f64,
   #[setting(
      key = "refreshMinutes",
      title = "Refresh every",
      description = "Minutes between reloads of the known people, channels and roles, from 1 to 120",
      default = 10.0
   )]
   refresh:  f64,
}

const LIVE: u32 = 1;
const HISTORY: u32 = 2;
const RELOAD: u32 = 3;

/// The most ids of each kind kept in memory.
const MOST_KNOWN: usize = 100_000;
/// One page of a table read; the cache answers at most 10000 rows a query.
const PAGE: usize = 10_000;

#[derive(Default)]
struct Known {
   users:    HashSet<u64>,
   /// Channel id to its server, if it has one.
   channels: HashMap<u64, Option<u64>>,
   roles:    HashSet<u64>,
   /// Message id to its channel.
   messages: HashMap<u64, u64>,
}

#[derive(Default)]
struct State {
   known:    Known,
   _live:    Vec<Subscription>,
   _history: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn digits(value: f64, fallback: usize) -> usize {
   if value.is_finite() { value.round().clamp(1.0, 20.0) as usize } else { fallback }
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn cell_id(cell: Option<&Cell>) -> Option<u64> {
   logic::key_id(&cell_text(cell)?)
}

/// Every row of `query` (which takes the last key seen as its one argument), a page at a time.
async fn pages(query: &str) -> Vec<Vec<Cell>> {
   let mut all = Vec::new();
   let mut after = String::new();
   while all.len() < MOST_KNOWN {
      let Ok(rows) = sql(query.to_owned(), vec![after.clone()]).await else {
         break;
      };
      let count = rows.rows.len();
      let Some(last) = rows.rows.last().and_then(|row| cell_text(row.first())) else {
         break;
      };
      after = last;
      all.extend(rows.rows);
      if count < PAGE {
         break;
      }
   }
   all
}

async fn load() -> Known {
   let mut known = Known::default();
   for row in pages("SELECT k FROM users WHERE k > ? ORDER BY k LIMIT 10000").await {
      known.users.extend(cell_id(row.first()));
   }
   let channels = "SELECT k, json_extract(CAST(v AS TEXT), '$.guild_id') FROM channels WHERE k > ? ORDER BY k LIMIT 10000";
   for row in pages(channels).await {
      if let Some(id) = cell_id(row.first()) {
         known.channels.insert(id, cell_id(row.get(1)));
      }
   }
   let roles = "SELECT k, json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k > ? ORDER BY k LIMIT 10000";
   for row in pages(roles).await {
      let Some(list) = cell_text(row.get(1)).and_then(|text| Value::parse(&text)) else {
         continue;
      };
      let items = list.items();
      let items = if items.is_empty() { list.entries().into_iter().map(|(_, role)| role).collect() } else { items };
      known.roles.extend(items.iter().filter_map(|role| {
         let id = role.get("id")?;
         id.unsigned().or_else(|| id.text()?.parse().ok())
      }));
   }
   if Options::load().messages {
      let messages = "SELECT k FROM messages ORDER BY k DESC LIMIT 10000";
      if let Ok(rows) = sql(messages.to_owned(), Vec::new()).await {
         for row in rows.rows {
            let Some(key) = cell_text(row.first()) else {
               continue;
            };
            let mut parts = key.split(':');
            if let (Some(channel), Some(message)) = (parts.next().and_then(|part| part.parse().ok()), parts.next().and_then(|part| part.parse().ok())) {
               known.messages.insert(message, channel);
            }
         }
      }
   }
   known
}

/// The text `content` becomes, or `None` to leave it.
fn translated(content: &str, author: Option<u64>, channel: Option<u64>, guild: Option<u64>, id: Option<u64>) -> Option<String> {
   let options = Options::load();
   if logic::already_mentions(content) {
      return None;
   }
   let mine = matches!((author, current_user()), (Some(author), Some(me)) if author == me);
   if mine && !options.own {
      return None;
   }
   let min = digits(options.min, 17);
   let max = digits(options.max, 19).max(min);
   STATE.with_borrow_mut(|state| {
      let known = &mut state.known;
      if let Some(author) = author
         && known.users.len() < MOST_KNOWN
      {
         known.users.insert(author);
      }
      if let (Some(channel), Some(id)) = (channel, id)
         && known.messages.len() < MOST_KNOWN
      {
         known.messages.insert(id, channel);
      }
      logic::translate(content, min, max, |found| {
         if options.users && known.users.contains(&found) {
            Some(logic::replacement(Kind::User, found, 0, None))
         } else if options.channels && known.channels.contains_key(&found) {
            Some(logic::replacement(Kind::Channel, found, 0, None))
         } else if options.roles && known.roles.contains(&found) {
            Some(logic::replacement(Kind::Role, found, 0, None))
         } else if options.messages && Some(found) != id {
            let place = *known.messages.get(&found)?;
            let server = known.channels.get(&place).copied().flatten().or(guild.filter(|_| Some(place) == channel));
            Some(logic::replacement(Kind::Message, found, place, server))
         } else {
            None
         }
      })
   })
}

fn translate_message(message: &Message) {
   let Some(content) = message.content() else {
      return;
   };
   let author = message.author().and_then(|user| user.id());
   if let Some(text) = translated(&content, author, message.channel(), message.guild(), message.id()) {
      let _ = message.set_content(&text);
   }
}

struct IdTranslater;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, discord_write, gateway],
   description: "Turns bare Discord ids in messages into mentions and links",
   version: "0.1.0",
   author: "HaloCord (from TestCord's ID Translater by Nightcord)",
)]
impl Plugin for IdTranslater {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let live = [Event::MessageCreate, Event::MessageUpdate]
         .into_iter()
         .map(|event| intercept(LIVE, event.name(), all).map_err(|err| err.name().to_owned()))
         .collect::<Result<Vec<_>, _>>()?;
      let route = |method: Option<Method>, endpoint: Api| Route { method, endpoint: endpoint.into() };
      let history = vec![
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Messages)),
         intercept_responses(HISTORY, &route(Some(Method::Get), Api::Pins)),
         intercept_responses(HISTORY, &route(None, Api::Search)),
      ];
      STATE.with_borrow_mut(|state| {
         state._live = live;
         state._history = history;
      });
      defer(RELOAD, 0);
      Ok(())
   }

   async fn deferred(_tag: u32, _id: u64) {
      loop {
         let known = load().await;
         STATE.with_borrow_mut(|state| state.known = known);
         let minutes = Options::load().refresh;
         let minutes = if minutes.is_finite() { minutes.clamp(1.0, 120.0) } else { 10.0 };
         sleep((minutes * 60_000.0) as u32).await;
      }
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if key == OptionsKey::Messages {
         let known = load().await;
         STATE.with_borrow_mut(|state| state.known = known);
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(content) = payload.content()
         && let Some(text) = translated(&content, payload.author(), payload.channel(), payload.guild(), payload.id())
      {
         let _ = set_content(payload, &text);
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status) {
         for message in body.messages() {
            translate_message(&message);
         }
      }
      None
   }
}
