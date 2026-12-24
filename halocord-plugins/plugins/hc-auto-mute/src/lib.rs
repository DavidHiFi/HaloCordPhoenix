mod logic;

use std::cell::RefCell;

use logic::Watch;
use sunbird::plugin::{
   discord::get,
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
      sleep,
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
      Cell,
      sql,
   },
   ui::toast,
   voice,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Mute after inactivity",
      description = "Mute you after the silence timeout you set below",
      default = true
   )]
   enabled:         bool,
   #[setting(
      key = "timeout",
      title = "Inactivity timeout (seconds)",
      description = "Seconds of silence before the inactivity mute, from 15 to 900",
      default = 300.0
   )]
   timeout:         f64,
   #[setting(
      key = "nonFriendJoinsChannel",
      title = "Mute when a non-friend joins",
      description = "Mute you when someone who is not your friend or a bot joins your voice channel",
      default = true
   )]
   non_friend:      bool,
   #[setting(key = "notify", title = "Say when it mutes you", description = "A short message when Auto Mute mutes you, and why", default = true)]
   notify:          bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Look,
   Friend,
   Unfriend,
}

/// Discord's relationship type for friends.
const FRIEND: u64 = 1;

struct State {
   hooks:   Vec<Subscription>,
   /// None until Discord has given the list. Nobody counts as a stranger before that.
   friends: Option<Vec<u64>>,
   watch:   Watch,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State { hooks: Vec::new(), friends: None, watch: Watch::default() });
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// The first row of `query`, or none when the client's cache has nothing.
async fn first_row(query: &str, key: String) -> Option<Vec<Cell>> {
   sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) if !text.is_empty() => Some(text.clone()),
      _ => None,
   }
}

/// Someone's account, from the client's cache or else from Discord.
async fn account(user: u64) -> Option<Value> {
   let kept = first_row("SELECT CAST(v AS TEXT) FROM users WHERE k = ? LIMIT 1", format!("{user:020}")).await;
   if let Some(json) = kept.and_then(|row| text(row.first())).and_then(|json| Value::parse(&json)) {
      return Some(json);
   }
   let reply = get(format!("/users/{user}")).await.ok().filter(|reply| reply.status == 200)?;
   Value::parse(&reply.body)
}

/// The name `user` goes by in `guild`.
async fn name(guild: Option<u64>, user: u64, account: Option<&Value>) -> String {
   if let Some(guild) = guild {
      let query = "SELECT json_extract(CAST(v AS TEXT), '$.nick') FROM members WHERE k = ? LIMIT 1";
      let row = first_row(query, format!("{guild:020}:{user:020}")).await;
      if let Some(nick) = row.and_then(|row| text(row.first())) {
         return nick;
      }
   }
   ["global_name", "username"]
      .into_iter()
      .find_map(|key| account?.get(key)?.text().filter(|name| !name.is_empty()))
      .unwrap_or_else(|| "Someone".to_owned())
}

/// Mutes you and says `why`. False when Discord refused.
async fn mute(options: &Options, why: &str) -> bool {
   if let Err(err) = voice::set_self_mute(true).await {
      write(Level::Warn, &format!("hc-auto-mute: could not mute: {err:?}"));
      return false;
   }
   if options.notify {
      toast(why);
   }
   true
}

/// One look at the call: mutes you when a reason applies. Gives how long to wait for the next.
async fn look() -> u32 {
   let state = voice::state().await.ok();
   let Some((state, channel)) = state.and_then(|state| state.channel.map(|channel| (state, channel))) else {
      STATE.with_borrow_mut(|state| state.watch.look(None, false, &[], false, 0));
      return logic::OUT_OF_VOICE_MS;
   };
   let Ok(people) = voice::participants(Some(channel)).await else {
      return logic::IN_VOICE_MS;
   };
   let options = Options::load();
   let me = current_user();
   let ids: Vec<u64> = people.iter().map(|person| person.user).filter(|&user| Some(user) != me).collect();
   let speaking = people.iter().any(|person| Some(person.user) == me && person.speaking);
   let muted = state.self_mute || state.self_deaf;
   let strangers = STATE.with_borrow_mut(|held| {
      let found = held.watch.look(Some(channel), muted, &ids, speaking, now());
      if !options.non_friend {
         // So turning the setting on later is about who joins next.
         held.watch.trust(&found);
         return Vec::new();
      }
      let Some(friends) = &held.friends else {
         return Vec::new();
      };
      found.into_iter().filter(|user| !friends.contains(user)).collect()
   });
   let mut names = Vec::new();
   for &user in &strangers {
      let account = account(user).await;
      if account.as_ref().and_then(|json| json.get("bot")?.boolean()) == Some(true) {
         STATE.with_borrow_mut(|state| state.watch.trust(&[user]));
         continue;
      }
      names.push(name(state.guild, user, account.as_ref()).await);
   }
   if !names.is_empty() {
      if !mute(&options, &logic::joined(&names)).await {
         STATE.with_borrow_mut(|state| state.watch.trust(&strangers));
      }
      return logic::IN_VOICE_MS;
   }
   let idle = STATE.with_borrow(|state| state.watch.idle(now(), logic::timeout_ms(options.timeout)));
   if options.enabled && idle && !mute(&options, logic::SILENT).await {
      STATE.with_borrow_mut(|state| state.watch.restart(now()));
   }
   logic::IN_VOICE_MS
}

/// Reads the friend list from Discord.
async fn seed_friends() {
   if let Ok(reply) = get("/users/@me/relationships".to_owned()).await
      && reply.status == 200
      && let Some(list) = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)
   {
      let friends = list
         .items()
         .iter()
         .filter(|item| item.get("type").and_then(|kind| kind.unsigned()) == Some(FRIEND))
         .filter_map(|item| snowflake(&item.get("id")?))
         .collect();
      STATE.with_borrow_mut(|state| state.friends = Some(friends));
   }
}

struct AutoMute;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, voice],
   description: "Mutes you in voice after long silence, or when someone who is not your friend joins",
   version: "0.2.0",
   author: "HaloCord (from TestCord's AutoMute by x2b)",
   enabled: false,
)]
impl Plugin for AutoMute {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Friend, Event::RelationshipAdd.name()),
         (Hook::Friend, Event::RelationshipUpdate.name()),
         (Hook::Unfriend, Event::RelationshipRemove.name()),
      ] {
         let all = Filter { channel: None, guild: None, author: None };
         hooks.push(subscribe(hook.into(), event, all).map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      seed_friends().await;
      defer(Hook::Look.into(), 0);
      Ok(())
   }

   async fn account_switched(_user: u64) {
      STATE.with_borrow_mut(|state| {
         state.friends = None;
         state.watch = Watch::default();
      });
      seed_friends().await;
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Enabled | OptionsKey::Timeout) {
         STATE.with_borrow_mut(|state| state.watch.restart(now()));
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let Some(user) = json.get("id").as_ref().and_then(snowflake) else {
         return;
      };
      let kind = json.get("type").and_then(|kind| kind.unsigned());
      STATE.with_borrow_mut(|state| {
         let Some(friends) = &mut state.friends else {
            return;
         };
         // A removal names the old type, and an update that only changes a nickname may name none.
         match (tag, kind) {
            (Hook::Friend, Some(FRIEND)) if !friends.contains(&user) => friends.push(user),
            (Hook::Friend, Some(FRIEND) | None) | (Hook::Look, _) => {},
            (Hook::Friend, Some(_)) | (Hook::Unfriend, _) => friends.retain(|held| *held != user),
         }
      });
   }

   async fn deferred(_tag: Hook, id: u64) {
      // Asks again about once a minute while the friend list is missing.
      if id % 60 == 59 && STATE.with_borrow(|state| state.friends.is_none()) {
         seed_friends().await;
      }
      let wait = look().await;
      sleep(wait).await;
      defer(Hook::Look.into(), id.wrapping_add(1));
   }
}
