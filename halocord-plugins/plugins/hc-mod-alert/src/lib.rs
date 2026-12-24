mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::Server;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      PictureShape,
      notify,
      notify_picture,
      play_sound,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Rule {
   #[choice(value = "strict", label = "Can kick, ban, time out or manage the server")]
   Strict,
   #[choice(value = "broad", label = "Also anyone who can mute, move or delete messages")]
   Broad,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "owner", title = "Server owner", description = "Tell me when the server's owner joins", default = true)]
   owner:    bool,
   #[setting(key = "admins", title = "Admins", description = "Tell me when someone with Administrator joins", default = true)]
   admins:   bool,
   #[setting(key = "mods", title = "Moderators", description = "Tell me when a moderator joins", default = true)]
   mods:     bool,
   #[setting(
      key = "rule",
      title = "Who counts as a moderator",
      description = "Which role permissions make someone a moderator",
      default = Rule::Strict
   )]
   rule:     Rule,
   #[setting(
      key = "alreadyThere",
      title = "Check when I join",
      description = "When you join a voice channel, also tell you about staff already sitting in it",
      default = false
   )]
   already:  bool,
   #[setting(
      key = "cooldown",
      title = "Quiet time per person (seconds)",
      description = "Show at most one notice per person in this time",
      default = 120.0
   )]
   cooldown: f64,
   #[setting(key = "avatar", title = "Show their picture", description = "Put their profile picture on the notice", default = true)]
   avatar:   bool,
   #[setting(key = "sticky", title = "Keep notices open", description = "Leave each notice up until you close it", default = false)]
   sticky:   bool,
   #[setting(
      key = "sound",
      title = "Play an alarm",
      description = "Play AntiMod's alarm sound with each notice",
      default = true
   )]
   sound:    bool,
   #[setting(
      key = "volume",
      title = "Alarm volume",
      description = "How loud the alarm plays, from 0 to 100",
      default = 100.0
   )]
   volume:   f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   GuildUpdate,
   Role,
   RoleGone,
   Voice,
}

#[derive(Default)]
struct State {
   me:      Option<u64>,
   seats:   HashMap<u64, (u64, u64)>,
   servers: HashMap<u64, Server>,
   members: HashMap<(u64, u64), Vec<u64>>,
   names:   HashMap<u64, (String, Option<String>)>,
   last:    HashMap<u64, u64>,
   hooks:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn ids(list: Option<Value>) -> Vec<u64> {
   list.map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|each| each.text().and_then(|text| text.parse().ok()).or_else(|| each.unsigned()))
      .collect()
}

fn role(server: &mut Server, each: &Value) {
   if let Some(role) = id(each, "id") {
      let bits = each.get("permissions").and_then(|bits| bits.text()).map_or(0, |text| logic::bits(&text));
      server.roles.insert(role, bits);
   }
}

/// A server's owner and roles, from a READY or GUILD_CREATE guild or a stored guild row.
fn server(guild: &Value) -> Server {
   let owner = id(guild, "owner_id").or_else(|| guild.get("properties").and_then(|props| id(&props, "owner_id")));
   let mut server = Server { owner, roles: HashMap::new() };
   for each in guild.get("roles").map(|list| list.items()).unwrap_or_default() {
      role(&mut server, &each);
   }
   server
}

fn learn(member: &Value) {
   let Some(user) = member.get("user") else {
      return;
   };
   let Some(user_id) = id(&user, "id") else {
      return;
   };
   let name = member
      .get("nick")
      .and_then(|nick| nick.text())
      .filter(|nick| !nick.is_empty())
      .or_else(|| user.get("global_name")?.text().filter(|name| !name.is_empty()))
      .or_else(|| user.get("username")?.text());
   if let Some(name) = name {
      let avatar = user.get("avatar").and_then(|hash| hash.text());
      STATE.with_borrow_mut(|state| state.names.insert(user_id, (name, avatar)));
   }
}

fn seed(guild: &Value) {
   let Some(guild_id) = id(guild, "id") else {
      return;
   };
   let info = server(guild);
   STATE.with_borrow_mut(|state| {
      if info.owner.is_some() || !info.roles.is_empty() {
         state.servers.insert(guild_id, info);
      }
      for seat in guild.get("voice_states").map(|list| list.items()).unwrap_or_default() {
         if let (Some(user), Some(channel)) = (id(&seat, "user_id"), id(&seat, "channel_id")) {
            state.seats.insert(user, (guild_id, channel));
         }
      }
   });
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

/// The server's owner and roles, from what the gateway sent or the client's own store.
async fn server_info(guild: u64) -> Option<Server> {
   if let Some(known) = STATE.with_borrow(|state| state.servers.get(&guild).cloned()) {
      return Some(known);
   }
   let row = first_text("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ? LIMIT 1", format!("{guild:020}")).await?;
   let info = server(&Value::parse(&row)?);
   STATE.with_borrow_mut(|state| state.servers.insert(guild, info.clone()));
   Some(info)
}

async fn member_roles(guild: u64, user: u64) -> Vec<u64> {
   if let Some(known) = STATE.with_borrow(|state| state.members.get(&(guild, user)).cloned()) {
      return known;
   }
   let row = first_text(
      "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ? LIMIT 1",
      format!("{guild:020}:{user:020}"),
   )
   .await;
   let roles = ids(row.as_deref().and_then(Value::parse));
   STATE.with_borrow_mut(|state| state.members.insert((guild, user), roles.clone()));
   roles
}

async fn member_name(guild: u64, user: u64) -> Option<String> {
   first_text(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.nick'), json_extract(CAST(v AS TEXT), '$.user.global_name'), json_extract(CAST(v AS TEXT), '$.user.username')) FROM members WHERE k = ? LIMIT 1",
      format!("{guild:020}:{user:020}"),
   )
   .await
}

fn avatar_url(user: u64, hash: Option<&str>) -> String {
   match hash {
      Some(hash) if !hash.is_empty() => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=128"),
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

/// Checks one person who is now in the caller's channel, and shows a notice if they're staff.
async fn check(guild: u64, user: u64, joined: bool) {
   let options = Options::load();
   let Some(info) = server_info(guild).await else {
      return;
   };
   let roles = member_roles(guild, user).await;
   let mask = match options.rule {
      Rule::Strict => logic::STRICT,
      Rule::Broad => logic::BROAD,
   };
   let Some(rank) = info.rank(guild, user, &roles, mask) else {
      return;
   };
   if !logic::wanted(rank, options.owner, options.admins, options.mods) {
      return;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a day")]
   let gap = (options.cooldown.clamp(0.0, 86_400.0) * 1000.0) as u64;
   let time = now();
   let allowed = STATE.with_borrow_mut(|state| {
      match state.last.get(&user) {
         Some(&last) if time.saturating_sub(last) < gap => false,
         _ => {
            state.last.insert(user, time);
            true
         },
      }
   });
   if !allowed {
      return;
   }
   let known = STATE.with_borrow(|state| state.names.get(&user).cloned());
   let (name, avatar) = match known {
      Some(known) => known,
      None => (member_name(guild, user).await.unwrap_or_else(|| format!("User {user}")), None),
   };
   let what = if joined { "joined your voice channel" } else { "is in this voice channel" };
   let title = format!("{}: {name}", rank.label());
   if options.avatar {
      notify_picture(&title, Some(what), options.sticky, &avatar_url(user, avatar.as_deref()), PictureShape::Circle);
   } else {
      notify(&title, Some(what), options.sticky);
   }
   if options.sound
      && let Err(err) = play_sound(Some(&logic::alarm_wav()), logic::volume(options.volume))
   {
      write(Level::Info, &format!("Mod alert: alarm did not play ({})", err.name()));
   }
}

async fn voice(json: &Value) {
   let Some(user) = id(json, "user_id") else {
      return;
   };
   let guild = id(json, "guild_id");
   let channel = id(json, "channel_id");
   if let Some(member) = json.get("member") {
      learn(&member);
      if let Some(guild) = guild {
         let roles = ids(member.get("roles"));
         STATE.with_borrow_mut(|state| state.members.insert((guild, user), roles));
      }
   }
   let (before, me, mine) = STATE.with_borrow_mut(|state| {
      let before = match (guild, channel) {
         (Some(guild), Some(channel)) => state.seats.insert(user, (guild, channel)),
         _ => state.seats.remove(&user),
      };
      let me = state.me;
      let mine = me.and_then(|me| state.seats.get(&me).copied());
      (before, me, mine)
   });
   let Some((my_guild, my_channel)) = mine else {
      return;
   };
   if Some(user) == me {
      if Options::load().already && before.map(|seat| seat.1) != Some(my_channel) {
         let others: Vec<u64> = STATE.with_borrow(|state| {
            state
               .seats
               .iter()
               .filter(|(other, seat)| Some(**other) != me && seat.1 == my_channel)
               .map(|(other, _)| *other)
               .collect()
         });
         for other in others {
            check(my_guild, other, false).await;
         }
      }
      return;
   }
   if channel == Some(my_channel) && before.map(|seat| seat.1) != Some(my_channel) {
      check(my_guild, user, true).await;
   }
}

struct ModAlert;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Shows a notice when the server's owner, an admin or a moderator joins the voice channel you're in",
   version: "0.3.1",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for ModAlert {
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
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(|err| err.name().to_owned())?);
      }
      // Role and owner changes keep the cache right; a build without these names still works.
      for (hook, event) in [
         (Hook::GuildUpdate, "GUILD_UPDATE"),
         (Hook::Role, "GUILD_ROLE_CREATE"),
         (Hook::Role, "GUILD_ROLE_UPDATE"),
         (Hook::RoleGone, "GUILD_ROLE_DELETE"),
      ] {
         if let Ok(hook) = subscribe(hook.into(), event, all()) {
            hooks.push(hook);
         }
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.me = current_user();
      });
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let me = json.get("user").and_then(|user| id(&user, "id"));
            STATE.with_borrow_mut(|state| {
               state.me = me.or(state.me);
               state.seats.clear();
               state.servers.clear();
               state.members.clear();
            });
            for guild in json.get("guilds").map(|list| list.items()).unwrap_or_default() {
               seed(&guild);
            }
         },
         Hook::Guild => {
            match json.get("guilds") {
               Some(guilds) => {
                  for guild in guilds.items() {
                     seed(&guild);
                  }
               },
               None => seed(&json),
            }
         },
         Hook::GuildUpdate => {
            if let (Some(guild), Some(owner)) = (id(&json, "id"), id(&json, "owner_id")) {
               STATE.with_borrow_mut(|state| state.servers.entry(guild).or_default().owner = Some(owner));
            }
         },
         Hook::Role => {
            if let (Some(guild), Some(each)) = (id(&json, "guild_id"), json.get("role")) {
               STATE.with_borrow_mut(|state| {
                  if let Some(server) = state.servers.get_mut(&guild) {
                     role(server, &each);
                  }
               });
            }
         },
         Hook::RoleGone => {
            if let (Some(guild), Some(gone)) = (id(&json, "guild_id"), id(&json, "role_id")) {
               STATE.with_borrow_mut(|state| {
                  if let Some(server) = state.servers.get_mut(&guild) {
                     server.roles.remove(&gone);
                  }
               });
            }
         },
         Hook::Voice => voice(&json).await,
      }
   }
}
