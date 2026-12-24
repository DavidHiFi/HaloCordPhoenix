//! Universal Volume (TestCord's UniversalVolume idea): everyone in your voice
//! channel is set to one volume on this device, and people who join later land
//! at the same level. Your own volume is never touched, and volumes go back
//! to whatever you set by hand once you leave (Discord keeps per-person
//! volumes, so hand-set ones after that are yours again).
mod logic;

use std::collections::BTreeSet;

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
   log::{
      Level,
      write,
   },
   voice,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "targetVolume",
      title = "Everyone's volume",
      description = "The volume everyone in your voice channel is set to, from 0 to 200",
      default = 100.0
   )]
   target: f64,
}

const LEVEL: u32 = 0;

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   channel:  Option<u64>,
   leveled:  BTreeSet<u64>,
}

thread_local! {
   static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State { hooks: Vec::new(), channel: None, leveled: BTreeSet::new() }) };
}

/// Sets everyone in the channel you are in now who is not set yet. Runs off
/// the gateway hook, which must not wait on the voice engine.
async fn level() {
   let Ok(state) = voice::state().await else { return };
   let channel = state.channel;
   STATE.with_borrow_mut(|state| {
      if state.channel != channel {
         state.channel = channel;
         state.leveled.clear();
      }
   });
   if channel.is_none() {
      return;
   }
   let Ok(people) = voice::participants(None).await else { return };
   let me = current_user();
   let target = logic::volume(Options::load().target);
   for person in people {
      let fresh = STATE.with_borrow(|state| logic::needs(person.user, me, state.leveled.contains(&person.user)));
      if !fresh {
         continue;
      }
      match voice::set_local_volume(person.user, target).await {
         Ok(()) => {
            STATE.with_borrow_mut(|state| {
               state.leveled.insert(person.user);
            });
         },
         Err(err) => {
            write(Level::Info, &format!("universal-volume: volume for {} refused ({})", person.user, err.name()));
         },
      }
   }
}

struct UniversalVolume;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   enabled: false,
   description: "Universal Volume: sets everyone in your voice channel to the same volume, new people too",
   version: "0.1.0",
   author: "Halo (from TestCord's UniversalVolume)",
)]
impl Plugin for UniversalVolume {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hooks = vec![
         subscribe(LEVEL, Event::VoiceStateUpdate.name(), all).map_err(|err| err.name().to_owned())?,
      ];
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      defer(LEVEL, 0);
      Ok(())
   }

   async fn gateway_event(_tag: u32, _payload: &Payload) {
      defer(LEVEL, 0);
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if matches!(key, OptionsKey::Target) {
         STATE.with_borrow_mut(|state| state.leveled.clear());
         defer(LEVEL, 0);
      }
   }

   async fn deferred(_tag: u32, _run: u64) {
      level().await;
   }
}