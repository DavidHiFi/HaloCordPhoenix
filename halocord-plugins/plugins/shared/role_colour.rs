//! The colour Discord gives a person's name in a server, from what this computer already has.
//! Include it with `#[path = "../../shared/role_colour.rs"] mod role_colour;`. The plugin needs
//! the `gateway` grant and `hcs-logic`.
//!
//! `known` answers at once and can be called while drawing. When it has no answer yet, `defer`
//! the lookup, await `colour`, and redraw. Pass every event from `watch` to `heard`, which keeps
//! the answers right as roles change.
#![allow(dead_code, reason = "each plugin uses its own share of these")]

use std::{
   cell::RefCell,
   collections::HashMap,
   rc::Rc,
};

use hcs_logic::roles::{
   Role,
   split_key,
   top_colour,
};

use crate::sunbird::plugin::{
   gateway::{
      Filter,
      Subscription,
      subscribe,
   },
   host::sleep,
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::current_place,
};

/// People remembered before the list starts over.
const KEPT: usize = 8192;
/// Discord saves a changed role a moment after it announces it.
const SAVED_MS: u32 = 1500;

/// Every event that can change someone's name colour.
const EVENTS: [&str; 6] = [
   "GUILD_MEMBERS_CHUNK",
   "GUILD_MEMBER_UPDATE",
   "GUILD_ROLE_CREATE",
   "GUILD_ROLE_DELETE",
   "GUILD_ROLE_UPDATE",
   "MESSAGE_CREATE",
];

/// The open chat. `guild` is none in a private chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Here {
   pub channel: Option<u64>,
   pub guild:   Option<u64>,
}

/// Whose colour an event changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
   Nobody,
   People(Vec<u64>),
   Everyone,
}

#[derive(Default)]
struct Cache {
   here:   Here,
   guilds: HashMap<u64, Option<u64>>,
   roles:  HashMap<u64, Rc<[Role]>>,
   people: HashMap<(u64, u64), Option<u32>>,
}

thread_local! {
   static CACHE: RefCell<Cache> = RefCell::default();
}

fn id(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(value: &Value, name: &str) -> Option<u64> {
   id(&value.get(name)?)
}

fn ids(list: &Value) -> Vec<u64> {
   list.items().iter().filter_map(id).collect()
}

async fn first(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?.rows;
   match rows.first()?.first()? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

/// The server `channel` is in, when it was looked up before. The inner none is a private chat.
pub fn known_guild(channel: u64) -> Option<Option<u64>> {
   CACHE.with_borrow(|cache| cache.guilds.get(&channel).copied())
}

/// The server `channel` is in, or none for a private chat or a channel this computer never saw.
pub async fn guild_of(channel: u64) -> Option<u64> {
   if let Some(guild) = known_guild(channel) {
      return guild;
   }
   let key = first("SELECT k FROM channels WHERE k LIKE ? LIMIT 1", format!("%:{channel:020}")).await?;
   let guild = split_key(&key).map(|(guild, _)| guild).filter(|guild| *guild != 0);
   CACHE.with_borrow_mut(|cache| cache.guilds.insert(channel, guild));
   guild
}

/// Works out which chat is open. Desktop often names only the channel, so the server comes from
/// the channel. False when the user moved on meanwhile.
pub async fn arrive() -> bool {
   let place = current_place();
   let guild = match (place.guild, place.channel) {
      (Some(guild), _) => Some(guild),
      (None, Some(channel)) => guild_of(channel).await,
      (None, None) => None,
   };
   if current_place().channel != place.channel {
      return false;
   }
   CACHE.with_borrow_mut(|cache| cache.here = Here { channel: place.channel, guild });
   true
}

/// The open chat, or none until `arrive` has worked it out.
pub fn here() -> Option<Here> {
   let here = CACHE.with_borrow(|cache| cache.here);
   (here.channel == current_place().channel).then_some(here)
}

/// `guild`'s roles. Discord keeps them as a list or under their ids.
async fn roles_of(guild: u64) -> Rc<[Role]> {
   if let Some(roles) = CACHE.with_borrow(|cache| cache.roles.get(&guild).cloned()) {
      return roles;
   }
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ?";
   let Some(saved) = first(query, format!("{guild:020}")).await.and_then(|text| Value::parse(&text)) else {
      return Rc::default();
   };
   let mut list = saved.items();
   if list.is_empty() {
      list = saved.entries().into_iter().map(|entry| entry.1).collect();
   }
   let roles: Rc<[Role]> = list
      .iter()
      .filter_map(|role| {
         let colour = role
            .get("colors")
            .and_then(|colours| field(&colours, "primary_color"))
            .or_else(|| field(role, "color"))
            .unwrap_or(0);
         let colour = u32::try_from(colour).unwrap_or(0);
         Some((field(role, "id")?, colour, field(role, "position").unwrap_or(0)))
      })
      .collect();
   CACHE.with_borrow_mut(|cache| cache.roles.insert(guild, Rc::clone(&roles)));
   roles
}

/// Remembers the colour `held` gives `user`. True when it is news.
async fn learn(guild: u64, user: u64, held: &[u64]) -> bool {
   let colour = if held.is_empty() { None } else { top_colour(held, &roles_of(guild).await) };
   CACHE.with_borrow_mut(|cache| {
      if cache.people.len() >= KEPT {
         cache.people.clear();
      }
      cache.people.insert((guild, user), colour) != Some(colour)
   })
}

/// `user`'s name colour in `guild` when it is already known. The inner none is a person with no
/// coloured role.
pub fn known(guild: u64, user: u64) -> Option<Option<u32>> {
   CACHE.with_borrow(|cache| cache.people.get(&(guild, user)).copied())
}

/// `user`'s name colour (0xRRGGBB) in `guild`, or none without a coloured role.
pub async fn colour(guild: u64, user: u64) -> Option<u32> {
   if let Some(colour) = known(guild, user) {
      return colour;
   }
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ?";
   let saved = first(query, format!("{guild:020}:{user:020}")).await;
   let held = saved.and_then(|text| Value::parse(&text)).map(|list| ids(&list)).unwrap_or_default();
   learn(guild, user, &held).await;
   known(guild, user).flatten()
}

/// Subscribes to every event that can change a colour. A build without one goes without it.
pub fn watch(tag: u32) -> Vec<Subscription> {
   let all = Filter { channel: None, guild: None, author: None };
   EVENTS.iter().filter_map(|event| subscribe(tag, event, all).ok()).collect()
}

/// Takes in an event from `watch` and says whose colour changed.
pub async fn heard(event: &Value) -> Heard {
   let guild = field(event, "guild_id");
   if let (Some(guild), Some(members)) = (guild, event.get("members")) {
      let mut changed = Vec::new();
      for member in members.items() {
         let user = member.get("user").and_then(|user| field(&user, "id"));
         let held = member.get("roles").map(|list| ids(&list));
         if let (Some(user), Some(held)) = (user, held)
            && learn(guild, user, &held).await
         {
            changed.push(user);
         }
      }
      return if changed.is_empty() { Heard::Nobody } else { Heard::People(changed) };
   }
   // A message names its author's roles under `member`; a changed member is the event itself.
   let person = if let Some(author) = event.get("author") {
      event.get("member").and_then(|member| Some((field(&author, "id")?, ids(&member.get("roles")?))))
   } else if let Some(user) = event.get("user") {
      event.get("roles").and_then(|held| Some((field(&user, "id")?, ids(&held))))
   } else if event.get("role").is_some() || event.get("role_id").is_some() {
      let Some(guild) = guild else { return Heard::Nobody };
      sleep(SAVED_MS).await;
      CACHE.with_borrow_mut(|cache| {
         cache.roles.remove(&guild);
         cache.people.retain(|(place, _), _| *place != guild);
      });
      return Heard::Everyone;
   } else {
      None
   };
   match (guild, person) {
      (Some(guild), Some((user, held))) if learn(guild, user, &held).await => Heard::People(vec![user]),
      _ => Heard::Nobody,
   }
}
