mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Cooldown,
   Seats,
};
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::now,
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      PictureShape,
      notify,
      notify_picture,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "moves",
      title = "Tell me when a friend switches channel",
      description = "Also show a notice when a friend moves from one voice channel to another",
      default = false
   )]
   moves:    bool,
   #[setting(
      key = "skipMine",
      title = "Skip my own channel",
      description = "Stay quiet when a friend joins the voice channel you're already in, since Discord plays its own sound",
      default = false
   )]
   skip:     bool,
   #[setting(
      key = "cooldown",
      title = "Quiet time per friend (seconds)",
      description = "Show at most one notice per friend in this time, so a shaky connection doesn't flood the screen",
      default = 60.0
   )]
   cooldown: f64,
   #[setting(
      key = "avatar",
      title = "Show their picture",
      description = "Put the friend's profile picture on the notice",
      default = true
   )]
   avatar:   bool,
   #[setting(
      key = "sticky",
      title = "Keep notices open",
      description = "Leave each notice up until you close it",
      default = false
   )]
   sticky:   bool,
   #[setting(
      key = "ignore",
      title = "Friends to skip",
      description = "User IDs that never get a notice, separated by commas or spaces",
      default = ""
   )]
   ignore:   String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   Voice,
   Friend,
   Unfriend,
}

#[derive(Default)]
struct State {
   me:       Option<u64>,
   friends:  HashSet<u64>,
   seats:    Seats,
   cooldown: Cooldown,
   names:    HashMap<u64, (String, Option<String>)>,
   hooks:    Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// Learns a name and picture from a user object, preferring a server nickname.
fn learn(user: &Value, nick: Option<String>) {
   let Some(user_id) = id(user, "id") else {
      return;
   };
   let name = nick
      .filter(|nick| !nick.is_empty())
      .or_else(|| user.get("global_name")?.text().filter(|name| !name.is_empty()))
      .or_else(|| user.get("username")?.text());
   if let Some(name) = name {
      let avatar = user.get("avatar").and_then(|hash| hash.text());
      STATE.with_borrow_mut(|state| state.names.insert(user_id, (name, avatar)));
   }
}

/// A relationship object: type 1 is a friend.
fn relationship(each: &Value) {
   let user = id(each, "id").or_else(|| each.get("user").and_then(|user| id(&user, "id")));
   let Some(user) = user else {
      return;
   };
   let friend = each.get("type").and_then(|kind| kind.unsigned()) == Some(1);
   if let Some(profile) = each.get("user") {
      learn(&profile, each.get("nickname").and_then(|nick| nick.text()));
   }
   STATE.with_borrow_mut(|state| {
      if friend {
         state.friends.insert(user);
      } else {
         state.friends.remove(&user);
      }
   });
}

fn seed_guild(guild: &Value) {
   for seat in guild.get("voice_states").map(|list| list.items()).unwrap_or_default() {
      if let Some(user) = id(&seat, "user_id") {
         STATE.with_borrow_mut(|state| state.seats.seed(user, id(&seat, "channel_id")));
      }
   }
}

async fn first_text(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   let text = match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   };
   text.filter(|text| !text.is_empty())
}

async fn channel_name(channel: u64) -> Option<String> {
   first_text(
      "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE k LIKE ? LIMIT 1",
      format!("%:{channel:020}"),
   )
   .await
}

async fn guild_name(guild: u64) -> Option<String> {
   first_text(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.name'), json_extract(CAST(v AS TEXT), '$.properties.name')) FROM guilds WHERE k = ? LIMIT 1",
      format!("{guild:020}"),
   )
   .await
}

async fn member_name(user: u64) -> Option<String> {
   first_text(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.nick'), json_extract(CAST(v AS TEXT), '$.user.global_name'), json_extract(CAST(v AS TEXT), '$.user.username')) FROM members WHERE k LIKE ? LIMIT 1",
      format!("%:{user:020}"),
   )
   .await
}

/// Friends from the account itself, for when the plugin starts after Discord's first full list.
async fn load_friends() {
   let Ok(response) = get("/users/@me/relationships".to_owned()).await else {
      return;
   };
   if response.status != 200 {
      return;
   }
   if let Some(list) = Value::parse(&response.body) {
      for each in list.items() {
         relationship(&each);
      }
   }
}

fn ignored(user: u64, list: &str) -> bool {
   list
      .split(|c: char| c == ',' || c.is_whitespace())
      .filter_map(|part| part.trim().parse::<u64>().ok())
      .any(|skip| skip == user)
}

async fn voice(json: &Value) {
   let Some(user) = id(json, "user_id") else {
      return;
   };
   if let Some(member) = json.get("member")
      && let Some(profile) = member.get("user")
   {
      learn(&profile, member.get("nick").and_then(|nick| nick.text()));
   }
   let channel = id(json, "channel_id");
   let options = Options::load();
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a day")]
   let gap = (options.cooldown.clamp(0.0, 86_400.0) * 1000.0) as u64;
   let change = STATE.with_borrow_mut(|state| {
      let mine = state.me.and_then(|me| state.seats.seat(me));
      let change = state.seats.update(user, channel)?;
      let wanted = state.friends.contains(&user)
         && Some(user) != state.me
         && (options.moves || matches!(change, logic::Change::Joined(_)))
         && !(options.skip && mine.is_some() && mine == channel)
         && !ignored(user, &options.ignore);
      (wanted && state.cooldown.allow(user, now(), gap)).then_some(change)
   });
   let Some(change) = change else {
      return;
   };
   let room = match channel {
      Some(channel) => channel_name(channel).await,
      None => None,
   };
   let server = match id(json, "guild_id") {
      Some(guild) => guild_name(guild).await,
      None => None,
   };
   let known = STATE.with_borrow(|state| state.names.get(&user).cloned());
   let (name, avatar) = match known {
      Some(known) => known,
      None => (member_name(user).await.unwrap_or_else(|| "A friend".to_owned()), None),
   };
   let body = logic::body(change, room.as_deref(), server.as_deref());
   if options.avatar {
      let url = logic::avatar_url(user, avatar.as_deref());
      notify_picture(&name, Some(&body), options.sticky, &url, PictureShape::Circle);
   } else {
      notify(&name, Some(&body), options.sticky);
   }
}

struct FriendJoinsNote;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_read],
   description: "Shows a notice when a friend joins a voice channel in a server you share. The first look only remembers who's there",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for FriendJoinsNote {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::ReadySupplemental.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::Friend, Event::RelationshipAdd.name()),
         (Hook::Friend, Event::RelationshipUpdate.name()),
         (Hook::Unfriend, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.me = sunbird::plugin::host::current_user();
      });
      load_friends().await;
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let me = json.get("user").and_then(|user| id(&user, "id"));
            STATE.with_borrow_mut(|state| {
               state.me = me.or(state.me);
               state.friends.clear();
               state.seats.reset();
            });
            for each in json.get("relationships").map(|list| list.items()).unwrap_or_default() {
               relationship(&each);
            }
            for user in json.get("users").map(|list| list.items()).unwrap_or_default() {
               learn(&user, None);
            }
            for guild in json.get("guilds").map(|list| list.items()).unwrap_or_default() {
               seed_guild(&guild);
            }
            STATE.with_borrow_mut(|state| state.seats.mark_ready());
         },
         Hook::Guild => {
            match json.get("guilds") {
               Some(guilds) => {
                  for guild in guilds.items() {
                     seed_guild(&guild);
                  }
               },
               None => seed_guild(&json),
            }
         },
         Hook::Voice => voice(&json).await,
         Hook::Friend => relationship(&json),
         Hook::Unfriend => {
            if let Some(user) = id(&json, "id") {
               STATE.with_borrow_mut(|state| state.friends.remove(&user));
            }
         },
      }
   }
}
