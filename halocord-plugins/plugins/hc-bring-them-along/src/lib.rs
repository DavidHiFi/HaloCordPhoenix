mod logic;

use std::cell::RefCell;

use logic::Seats;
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
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   ui::toast,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "people",
      title = "People to bring",
      description = "User ids, one per line. Text after # on a line is a note for you",
      default = "",
      multiline
   )]
   people:  String,
   #[setting(
      key = "onlyServers",
      title = "Only these servers",
      description = "Server ids, one per line. Empty means every server",
      default = "",
      multiline
   )]
   only:    String,
   #[setting(
      key = "gap",
      title = "Gap between moves",
      description = "How long to wait between moving one person and the next, in milliseconds",
      default = 400.0
   )]
   gap:     f64,
   #[setting(
      key = "notify",
      title = "Say who moved",
      description = "Show a short note with how many people were brought along",
      default = true
   )]
   notify:  bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   Voice,
}

#[derive(Default)]
struct State {
   seats: Seats,
   hooks: Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn guild(state: &mut State, guild: &Value) {
   let Some(at) = id(guild, "id") else {
      return;
   };
   if let Some(list) = guild.get("voice_states").filter(|list| list.kind() == Kind::Array) {
      state.seats.clear_guild(at);
      for seat in list.items() {
         if let Some(user) = id(&seat, "user_id") {
            state.seats.set(at, user, id(&seat, "channel_id"));
         }
      }
   }
}

fn guilds(state: &mut State, json: &Value) {
   if let Some(list) = json.get("guilds").filter(|list| list.kind() == Kind::Array) {
      for one in list.items() {
         guild(state, &one);
      }
   }
}

async fn bring(guild: u64, channel: u64) {
   let options = Options::load();
   let only = logic::ids(&options.only);
   if !only.is_empty() && !only.contains(&guild) {
      return;
   }
   let people = logic::ids(&options.people);
   let chosen = STATE.with_borrow_mut(|state| state.seats.take_to_bring(guild, channel, &people));
   if chosen.is_empty() {
      return;
   }
   let gap = options.gap.clamp(0.0, 5000.0) as u32;
   let (mut moved, mut refused) = (0_u32, 0_u32);
   for (at, person) in chosen.iter().enumerate() {
      if at > 0 && gap > 0 {
         sleep(gap).await;
      }
      let answer = send(Write {
         method: WriteMethod::Patch,
         path:   format!("/guilds/{guild}/members/{person}"),
         body:   Some(format!("{{\"channel_id\":\"{channel}\"}}")),
      })
      .await;
      match answer {
         Ok(response) if response.status < 300 => moved += 1,
         _ => refused += 1,
      }
   }
   if options.notify {
      let mut note = format!("Brought {moved} along");
      if refused > 0 {
         note.push_str(&format!(", {refused} could not be moved"));
      }
      toast(&note);
   }
}

struct BringThemAlong;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "This moves other people between voice channels as you. It only works where you may move members, and they see who moved them.",
   description: "When you join a voice channel, moves the people you list into it from other channels of that server, once each",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for BringThemAlong {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
      ] {
         let filter = Filter {
            channel: None,
            guild:   None,
            author:  None,
         };
         hooks.push(subscribe(hook.into(), event, filter).map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let joined = STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               state.seats.clear();
               guilds(state, &json);
               None
            },
            Hook::Supplemental => {
               guilds(state, &json);
               None
            },
            Hook::Guild => {
               guild(state, &json);
               None
            },
            Hook::Voice => {
               let user = id(&json, "user_id")?;
               let at = id(&json, "guild_id")?;
               let channel = id(&json, "channel_id");
               let before = state.seats.set(at, user, channel);
               if before != channel {
                  state.seats.moved(user);
               }
               // Only your own move into a new channel brings people along.
               (Some(user) == current_user() && channel.is_some() && before != channel)
                  .then(|| (at, channel.unwrap_or_default()))
            },
         }
      });
      if let Some((at, channel)) = joined {
         bring(at, channel).await;
      }
   }
}
