mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   discord::get,
   discord_write::command,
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
   ui::notify,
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
   #[setting(key = "notify", title = "Say when it mutes you", description = "A banner when Auto Mute mutes you, and why", default = true)]
   notify:          bool,
}

const POLL: u32 = 1;
const READ: u32 = 100;
/// Discord relationship type for friends.
const FRIEND: u64 = 1;

struct State {
   hooks:    Vec<Subscription>,
   friends:  Vec<u64>,
   people:   HashMap<u64, (bool, String)>,
   channel:  Option<u64>,
   present:  Vec<u64>,
   trusted:  Vec<u64>,
   spoken_at: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      hooks: Vec::new(),
      friends: Vec::new(),
      people: HashMap::new(),
      channel: None,
      present: Vec::new(),
      trusted: Vec::new(),
      spoken_at: 0,
   });
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

/// Your voice state as the client holds it: channel and whether you are
/// muted, from Discord's `voice_state` command.
async fn own_state() -> Option<(Option<u64>, bool)> {
   let reply = command("voice_state".to_owned(), "{}".to_owned()).await.ok()?;
   let json = Value::parse(&reply)?;
   if json.kind() != Kind::Object {
      return Some((None, false));
   }
   Some((
      json.get("channel_id").as_ref().and_then(snowflake),
      flag(&json, "self_mute"),
   ))
}

/// Who sits in `channel`: each person's id and whether they are speaking.
async fn participants(channel: u64) -> Vec<(u64, bool)> {
   let Ok(reply) = command("voice_participants".to_owned(), format!("{{\"channel_id\":\"{channel}\"}}")).await else {
      return Vec::new();
   };
   let Some(list) = Value::parse(&reply).filter(|list| list.kind() == Kind::Array) else {
      return Vec::new();
   };
   list.items()
      .iter()
      .filter_map(|person| {
         let user = person.get("user_id").as_ref().and_then(snowflake)?;
         Some((user, flag(person, "speaking")))
      })
      .collect()
}

/// Whether someone is a bot, and their display name, read once and kept.
async fn person(id: u64) -> (bool, String) {
   if let Some(found) = STATE.with_borrow(|state| state.people.get(&id).cloned()) {
      return found;
   }
   let mut found = (false, String::new());
   if let Ok(reply) = get(format!("/users/{id}")).await
      && reply.status == 200
      && let Some(json) = Value::parse(&reply.body)
   {
      found.0 = flag(&json, "bot");
      found.1 = json
         .get("global_name")
         .and_then(|value| value.text())
         .or_else(|| json.get("username").and_then(|value| value.text()))
         .unwrap_or_default();
   }
   STATE.with_borrow_mut(|state| {
      state.people.insert(id, found.clone());
   });
   found
}

fn say(options: &Options, text: &str) {
   if options.notify {
      notify("Auto Mute", Some(text), false);
   }
}

/// Mutes you and says why, when Auto Mute has a reason to.
async fn maybe_mute(options: &Options, untrusted: &[u64], in_voice: bool, muted: bool) {
   if muted || !in_voice {
      return;
   }
   if options.non_friend && !untrusted.is_empty() {
      let mut names = Vec::new();
      for &id in untrusted {
         let (_, name) = person(id).await;
         names.push(if name.is_empty() { "someone".to_owned() } else { name });
      }
      if voice::set_self_mute(true).await.is_ok() {
         say(options, &format!("{} joined your voice channel, so your mic has been muted", names.join(", ")));
      }
      return;
   }
   let spoken_at = STATE.with_borrow(|state| state.spoken_at);
   if options.enabled
      && logic::due(spoken_at, now(), logic::timeout_ms(options.timeout), true, false)
      && voice::set_self_mute(true).await.is_ok()
   {
      say(options, "You have been silent for a while, so your mic has been automatically muted");
   }
}

/// One look at your voice state: refreshes speaking and trust, and mutes
/// when a reason applies. People already in the channel when you join (or
/// while you are unmuted) are trusted, as the original trusts them.
async fn tick() {
   let options = Options::load();
   if !options.enabled && !options.non_friend {
      return;
   }
   let Some(me) = current_user() else {
      return;
   };
   let Some((channel, muted)) = own_state().await else {
      return;
   };
   let Some(channel) = channel else {
      STATE.with_borrow_mut(|state| {
         state.channel = None;
         state.present.clear();
         state.trusted.clear();
      });
      return;
   };
   let people = participants(channel).await;
   let ids: Vec<u64> = people.iter().map(|(id, _)| *id).collect();
   let speaking = people.iter().any(|(id, held)| *id == me && *held);
   let at = now();
   let (before, trusted) = STATE.with_borrow_mut(|state| {
      if state.channel != Some(channel) {
         state.channel = Some(channel);
         state.present = ids.clone();
         state.trusted = ids.clone();
         state.spoken_at = at;
         return (ids.clone(), ids.clone());
      }
      if speaking {
         state.spoken_at = at;
      }
      if !muted {
         for id in &ids {
            if !state.trusted.contains(id) {
               state.trusted.push(*id);
            }
         }
      }
      let before = state.present.clone();
      state.present = ids.clone();
      (before, state.trusted.clone())
   });
   let friends = STATE.with_borrow(|state| state.friends.clone());
   let mut untrusted = Vec::new();
   for id in logic::newcomers(&before, &ids) {
      if id == me || friends.contains(&id) || trusted.contains(&id) {
         continue;
      }
      if person(id).await.0 {
         continue;
      }
      untrusted.push(id);
   }
   maybe_mute(&options, &untrusted, true, muted).await;
}

/// Seeds the friend list from Discord's relationships.
async fn seed_friends() {
   if let Ok(reply) = get("/users/@me/relationships".to_owned()).await
      && reply.status == 200
      && let Some(list) = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)
   {
      let friends: Vec<u64> = list
         .items()
         .iter()
         .filter(|item| item.get("type").and_then(|kind| kind.unsigned()) == Some(FRIEND))
         .filter_map(|item| item.get("id").as_ref().and_then(snowflake))
         .collect();
      STATE.with_borrow_mut(|state| state.friends = friends);
   }
}

struct AutoMute;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write, voice],
   description: "Mutes you in voice after long silence, or when someone who is not your friend joins",
   version: "0.1.0",
   author: "HaloCord (from TestCord's AutoMute by x2b)",
   enabled: false,
)]
impl Plugin for AutoMute {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (index, event) in [
         Event::VoiceStateUpdate.name(),
         Event::RelationshipAdd.name(),
         Event::RelationshipUpdate.name(),
         Event::RelationshipRemove.name(),
      ]
      .into_iter()
      .enumerate()
      {
         hooks.push(
            subscribe(
               READ + u32::try_from(index).unwrap_or(0),
               event,
               Filter { channel: None, guild: None, author: None },
            )
            .map_err(|err| err.name().to_owned())?,
         );
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.spoken_at = now();
      });
      seed_friends().await;
      defer(POLL, 0);
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READ => {
            let me = current_user();
            if json.get("user_id").as_ref().and_then(snowflake) == me && me.is_some() {
               STATE.with_borrow_mut(|state| {
                  state.channel = None;
                  state.spoken_at = now();
               });
            }
         },
         x if (READ + 1..=READ + 3).contains(&x) => {
            let Some(user) = json.get("id").as_ref().and_then(snowflake) else {
               return;
            };
            let friend = json.get("type").and_then(|kind| kind.unsigned()) == Some(FRIEND);
            STATE.with_borrow_mut(|state| {
               if friend && !state.friends.contains(&user) {
                  state.friends.push(user);
               }
               if !friend {
                  state.friends.retain(|held| *held != user);
               }
            });
         },
         _ => {},
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      sleep(logic::POLL_MS).await;
      tick().await;
      defer(POLL, 0);
   }
}
