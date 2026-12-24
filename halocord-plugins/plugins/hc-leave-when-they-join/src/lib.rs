//! HaloCord's Leave when they join.

mod logic;

use std::cell::RefCell;

use logic::Roster;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::toast,
   voice::{
      leave,
      participants,
      state,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "people",
      title = "People",
      description = "User IDs, separated by commas or spaces. When one of them joins your call, you leave it",
      default = "",
      multiline
   )]
   people: String,
   #[setting(
      key = "notice",
      title = "Say why",
      description = "Show a short note when it leaves a call for you",
      default = true
   )]
   notice: bool,
}

const LEAVE: u32 = 1;
const LOOK: u32 = 2;

#[derive(Default)]
struct State {
   hooks:  Vec<Subscription>,
   people: Vec<u64>,
   roster: Roster,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

/// Every voice state in an event, one or many.
fn each_state(payload: &Payload, mut run: impl FnMut(&Value)) {
   let json = payload.json();
   match json.get("voice_states") {
      Some(list) => list.items().iter().for_each(run),
      None => run(&json),
   }
}

fn watch() -> Result<Vec<Subscription>, String> {
   let mut hooks = Vec::new();
   for event in [Event::VoiceStateUpdate.name(), Event::VoiceStateUpdateBatch.name()] {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      if let Ok(hook) = subscribe(0, event, all) {
         hooks.push(hook);
      }
   }
   if hooks.is_empty() {
      return Err("voice events cannot be watched in this build".to_owned());
   }
   Ok(hooks)
}

/// Marks the listed people already in `channel`, who don't count as joining it.
async fn look(channel: u64) {
   let Ok(there) = participants(Some(channel)).await else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      for person in there {
         if state.people.contains(&person.user) {
            state.roster.mark(person.user, channel);
         }
      }
   });
}

async fn joined(channel: u64) {
   let here = state().await.is_ok_and(|state| state.connected && state.channel == Some(channel));
   if !here {
      return;
   }
   match leave().await {
      Ok(()) if Options::load().notice => toast("Left the call: someone on your list joined"),
      Ok(()) => {},
      Err(err) => write(Level::Warn, &format!("hc-leave-when-they-join: could not leave: {}", err.name())),
   }
}

struct LeaveWhenTheyJoin;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   description: "Leaves the voice call when one of the people you list joins it. Someone already there when you arrive doesn't count",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for LeaveWhenTheyJoin {
   async fn init() -> Result<(), String> {
      let hooks = watch()?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.people = logic::ids(&Options::load().people);
      });
      if let Ok(voice) = state().await
         && let Some(channel) = voice.channel
      {
         look(channel).await;
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.people = logic::ids(&options.people));
      if let Ok(voice) = state().await
         && let Some(channel) = voice.channel
      {
         look(channel).await;
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let me = current_user();
      STATE.with_borrow_mut(|state| {
         if state.people.is_empty() {
            return;
         }
         each_state(payload, |json| {
            let Some(user) = field(json, "user_id") else {
               return;
            };
            let channel = field(json, "channel_id");
            if Some(user) == me {
               if state.roster.moved(user, channel) && let Some(channel) = channel {
                  defer(LOOK, channel);
               }
            } else if state.people.contains(&user)
               && state.roster.moved(user, channel)
               && let Some(channel) = channel
            {
               defer(LEAVE, channel);
            }
         });
      });
   }

   async fn deferred(tag: u32, channel: u64) {
      match tag {
         LEAVE => joined(channel).await,
         _ => look(channel).await,
      }
   }
}
