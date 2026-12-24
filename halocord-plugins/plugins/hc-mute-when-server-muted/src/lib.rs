//! HaloCord's Mute when server muted.

mod logic;

use std::cell::RefCell;

use logic::Watch;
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
      set_self_mute,
      state,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "notice",
      title = "Say when it mutes you",
      description = "Show a short note when your own mic is muted for you",
      default = true
   )]
   notice: bool,
}

#[derive(Default)]
struct State {
   hooks: Vec<Subscription>,
   watch: Watch,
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

struct MuteWhenServerMuted;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   description: "When a moderator server mutes you, mutes your own mic too, so you're not suddenly live when they lift it",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MuteWhenServerMuted {
   async fn init() -> Result<(), String> {
      let hooks = watch()?;
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some(me) = current_user() else {
         return;
      };
      each_state(payload, |json| {
         if field(json, "user_id") != Some(me) {
            return;
         }
         let flag = |key: &str| json.get(key).and_then(|value| value.boolean()).unwrap_or(false);
         let muted = flag("mute") && field(json, "channel_id").is_some();
         let fresh = STATE.with_borrow_mut(|state| state.watch.muted_now(muted));
         if fresh && !flag("self_mute") {
            defer(0, 0);
         }
      });
   }

   async fn deferred(_tag: u32, _id: u64) {
      if !state().await.is_ok_and(|state| state.connected && !state.self_mute) {
         return;
      }
      match set_self_mute(true).await {
         Ok(()) if Options::load().notice => toast("You were server muted, so your mic is muted too"),
         Ok(()) => {},
         Err(err) => write(Level::Warn, &format!("hc-mute-when-server-muted: {}", err.name())),
      }
   }
}
