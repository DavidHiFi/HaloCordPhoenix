//! Profile Badges: HaloCord's profile popout extras as profile badges, the one place Desktop
//! Phoenix lets a plugin draw on a profile (it draws no profile sections). Each is a badge in the
//! row under the name, with its words as the badge's tooltip:
//!
//! - In voice: the voice channel they are in now (BetterJoinedDate's neighbour UserVoiceShow).
//! - New account: accounts younger than a few days (NewUserIndicator).
//! - Account created: the day and time the account was made, and how long ago (BetterJoinedDate).
//! - Connections: one badge per linked account, with its logo, that opens the account's page
//!   (ShowConnections).
//!
//! They are added to `GET /users/{id}/profile` answers, after Discord's own badges, and Desktop
//! Sunbird's badge hook draws their pictures from the addresses given.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::Source;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      local_offset,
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
   stores::{
      Cell as StoreCell,
      sql,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Icons {
   #[choice(value = "logos", label = "Logos (Simple Icons)")]
   Logos,
   #[choice(value = "sites", label = "Site icons (each service's own)")]
   Sites,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "voice",
      title = "In voice",
      description = "A badge with the voice channel they are in now. Only people in voice since Discord started, or in servers it has sent, are known",
      default = true
   )]
   voice:       bool,
   #[setting(
      key = "newAccount",
      title = "New account",
      description = "A badge on accounts younger than the days below",
      default = true
   )]
   new_account: bool,
   #[setting(key = "newDays", title = "New for (days)", description = "How young an account gets the new account badge", default = 30.0)]
   new_days:    f64,
   #[setting(
      key = "created",
      title = "Account created",
      description = "A badge with the day and time the account was made, and how many days ago",
      default = true
   )]
   created:     bool,
   #[setting(
      key = "connections",
      title = "Connections",
      description = "A badge per linked account, with its logo, that opens the account's page. Shown in Streamer Mode too",
      default = true
   )]
   connections: bool,
   #[setting(
      key = "iconSource",
      title = "Connection icons",
      description = "Where the connection badges' pictures come from. Try site icons if the logos show blank",
      default = Icons::Logos
   )]
   icons:       Icons,
}

const PROFILE: u32 = 0;
const READY: u32 = 1;
const GUILD: u32 = 2;
const GUILD_GONE: u32 = 3;
const VOICE: u32 = 4;
const PASSIVE: u32 = 5;

/// Twemoji 15.1 (CC-BY 4.0) pictures: Desktop Phoenix draws profile badges from image addresses.
const TWEMOJI: &str = "https://cdn.jsdelivr.net/gh/jdecked/twemoji@15.1.0/assets/72x72";
const SPEAKER: &str = "1f50a";
const NEW: &str = "1f195";
const CALENDAR: &str = "1f5d3";
const GLOBE: &str = "1f310";
/// At most this many people's voice channels are kept.
const KEEP: usize = 50_000;

#[derive(Default)]
struct State {
   /// Who is in which voice channel: user to (server, channel); the server is none for calls.
   voice: HashMap<u64, (Option<u64>, u64)>,
   hooks: Vec<Subscription>,
   intercept: Option<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, field: &str) -> Option<u64> {
   let value = json.get(field)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn seat(state: &mut State, user: u64, guild: Option<u64>, channel: Option<u64>) {
   match channel {
      Some(channel) => {
         if state.voice.len() >= KEEP
            && !state.voice.contains_key(&user)
            && let Some(old) = state.voice.keys().next().copied()
         {
            state.voice.remove(&old);
         }
         state.voice.insert(user, (guild, channel));
      },
      None => {
         if logic::remove_voice(state.voice.get(&user).map(|(server, _)| *server), guild) {
            state.voice.remove(&user);
         }
      },
   }
}

/// A server's whole voice list, as READY and GUILD_CREATE send it.
fn guild_states(state: &mut State, guild: &Value) {
   let Some(guild_id) = id(guild, "id") else {
      return;
   };
   let Some(list) = guild.get("voice_states").filter(|list| list.kind() == Kind::Array) else {
      return;
   };
   state.voice.retain(|_, (server, _)| *server != Some(guild_id));
   for entry in list.items() {
      if let Some(user) = id(&entry, "user_id") {
         seat(state, user, Some(guild_id), id(&entry, "channel_id"));
      }
   }
}

fn read(tag: u32, json: &Value) {
   STATE.with_borrow_mut(|state| {
      match tag {
         READY => {
            state.voice.clear();
            if let Some(guilds) = json.get("guilds").filter(|list| list.kind() == Kind::Array) {
               for guild in guilds.items() {
                  guild_states(state, &guild);
               }
            }
         },
         GUILD => guild_states(state, json),
         GUILD_GONE => {
            if let Some(gone) = id(json, "id") {
               state.voice.retain(|_, (server, _)| *server != Some(gone));
            }
         },
         VOICE => {
            if let Some(user) = id(json, "user_id") {
               seat(state, user, id(json, "guild_id"), id(json, "channel_id"));
            }
         },
         PASSIVE => {
            let guild = id(json, "guild_id");
            if let Some(list) = json.get("updated_voice_states").filter(|list| list.kind() == Kind::Array) {
               for entry in list.items() {
                  if let Some(user) = id(&entry, "user_id") {
                     seat(state, user, guild, id(&entry, "channel_id"));
                  }
               }
            }
            if let Some(list) = json.get("removed_voice_states").filter(|list| list.kind() == Kind::Array) {
               for entry in list.items() {
                  if let Some(user) = entry.unsigned().or_else(|| entry.text()?.parse().ok()) {
                     seat(state, user, guild, None);
                  }
               }
            }
         },
         _ => {},
      }
   });
}

/// A voice channel's name, from Phoenix's cache.
async fn channel_name(guild: Option<u64>, channel: u64) -> Option<String> {
   let (query, key) = match guild {
      Some(guild) => ("SELECT CAST(v AS TEXT) FROM channels WHERE k = ? LIMIT 1", logic::channel_key(guild, channel)),
      None => ("SELECT CAST(v AS TEXT) FROM channels WHERE k LIKE ? LIMIT 1", format!("%:{channel:020}")),
   };
   let rows = sql(query.to_owned(), vec![key]).await.ok()?.rows;
   let StoreCell::Text(text) = rows.first()?.first()? else {
      return None;
   };
   Value::parse(text)?.get("name")?.text()
}

fn twemoji(code: &str) -> String {
   logic::badge_icon(&format!("{TWEMOJI}/{code}.png"))
}

/// Our badges for `user`'s profile, as (id, JSON) pairs in the order they show.
async fn ours(user: u64, profile: &Value, options: &Options) -> Vec<(String, String)> {
   let mut badges = Vec::new();
   let time = now();
   if options.voice
      && let Some((guild, channel)) = STATE.with_borrow(|state| state.voice.get(&user).copied())
   {
      let name = channel_name(guild, channel).await;
      let id = "hc-halo-profile-badges-voice".to_owned();
      let entry = logic::badge(&id, &logic::voice_text(name.as_deref()), &twemoji(SPEAKER), None);
      badges.push((id, entry));
   }
   // A negative or broken number counts as no days, so no account is new.
   let days = if options.new_days.is_finite() && options.new_days > 0.0 { options.new_days as u64 } else { 0 };
   if options.new_account && logic::is_new(user, time, days) {
      let id = "hc-halo-profile-badges-new".to_owned();
      let entry = logic::badge(&id, &logic::new_text(user, time), &twemoji(NEW), None);
      badges.push((id, entry));
   }
   if options.created {
      let offset = local_offset(logic::created_ms(user));
      let id = "hc-halo-profile-badges-created".to_owned();
      let entry = logic::badge(&id, &logic::created_text(user, time, offset), &twemoji(CALENDAR), None);
      badges.push((id, entry));
   }
   if options.connections
      && let Some(list) = profile.get("connected_accounts").filter(|list| list.kind() == Kind::Array)
   {
      let source = match options.icons {
         Icons::Logos => Source::Logos,
         Icons::Sites => Source::Sites,
      };
      for (index, account) in list.items().iter().enumerate() {
         let kind = account.get("type").and_then(|kind| kind.text()).unwrap_or_default();
         let Some((label, logo, site)) = logic::service(&kind) else {
            continue;
         };
         let account_id = account.get("id").and_then(|id| id.text()).unwrap_or_default();
         let name = account.get("name").and_then(|name| name.text()).unwrap_or_default();
         let verified = account.get("verified").and_then(|verified| verified.boolean()).unwrap_or(false);
         let link = logic::account_url(&kind, &account_id, &name);
         let id = format!("hc-halo-profile-badges-connection-{index}");
         let icon = logic::icon_url(source, logo, site).map_or_else(|| twemoji(GLOBE), |url| logic::badge_icon(&url));
         let entry = logic::badge(&id, &logic::connection_text(label, &name, verified), &icon, link.as_deref());
         badges.push((id, entry));
      }
   }
   badges
}

struct ProfileBadges;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write, http],
   description: "Profile Badges: badges on profiles for the voice channel someone is in, a new account, when the account was made, and each linked account",
   version: "0.1.1",
   author: "Halo",
)]
impl Plugin for ProfileBadges {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      // A build that lacks an event skips only that one.
      let hooks = [
         (READY, Event::Ready.name()),
         (GUILD, Event::GuildCreate.name()),
         (GUILD_GONE, Event::GuildDelete.name()),
         (VOICE, Event::VoiceStateUpdate.name()),
         (PASSIVE, Event::PassiveUpdateV2.name()),
      ]
      .into_iter()
      .filter_map(|(tag, event)| subscribe(tag, event, all).ok())
      .collect();
      let intercept = intercept_responses(PROFILE, &Route {
         method:   Some(Method::Get),
         endpoint: Endpoint::Path(Pattern { prefix: "/users/".to_owned(), suffix: Some("/profile".to_owned()) }),
      });
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.intercept = Some(intercept);
      });
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      read(tag, &payload.json());
   }

   async fn discord_rewrite_response(_tag: u32, request: Request, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let user = logic::profile_user(&request.path, current_user())?;
      let text = body.text()?;
      let profile = Value::parse(&text)?;
      if profile.kind() != Kind::Object {
         return None;
      }
      let options = Options::load();
      let badges = ours(user, &profile, &options).await;
      if badges.is_empty() {
         return None;
      }
      let theirs = profile.get("badges").map(|list| list.items().iter().map(Value::to_text).collect::<Vec<_>>()).unwrap_or_default();
      if !profile.set("badges", &logic::merged(&theirs, &badges)) {
         write(Level::Warn, "hc-halo-profile-badges: could not add badges to a profile");
         return None;
      }
      Some(Response { status, body: profile.to_text() })
   }
}
