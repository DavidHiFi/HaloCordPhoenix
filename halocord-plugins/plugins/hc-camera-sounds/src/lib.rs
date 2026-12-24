//! Camera Sounds (HaloCord for Yapfast): plays a chime when someone in your call turns their
//! camera on, and another when they turn it off.
//!
//! The original played Discord's own stream start and stop sounds. Phoenix has no call that
//! plays one of its sounds by name (`sound_file` only says which sound a notification uses), so
//! this plays its own short rising chime for on and falling chime for off.

mod logic;

use std::cell::RefCell;

use logic::Cameras;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   ui::play_sound,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "volume",
      title = "Volume",
      description = "How loud the chimes play, from 0 to 100",
      default = 60.0
   )]
   volume:   f64,
   #[setting(
      key = "playInPrivate",
      title = "In DM calls",
      description = "Play in calls in DMs and group DMs",
      default = true
   )]
   private:  bool,
   #[setting(
      key = "playInServer",
      title = "In server voice channels",
      description = "Play in voice channels on servers",
      default = true
   )]
   server:   bool,
   #[setting(
      key = "whenOff",
      title = "When a camera turns off",
      description = "Also play the stop chime when someone turns their camera off",
      default = true
   )]
   when_off: bool,
   #[setting(
      key = "ignoreSelf",
      title = "Skip my own camera",
      description = "Stay quiet when you turn your own camera on or off",
      default = true
   )]
   skip_me:  bool,
}

#[derive(Default)]
struct State {
   cameras: Cameras,
   private: bool,
   chimes:  Option<(Vec<u8>, Vec<u8>)>,
   _hook:   Option<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|inner| inner.unsigned())
}

fn chime(on: bool, volume: u8) {
   let played = STATE.with_borrow_mut(|state| {
      let (start, stop) = state.chimes.get_or_insert_with(|| (logic::chime(true), logic::chime(false)));
      play_sound(Some(if on { start.as_slice() } else { stop.as_slice() }), volume)
   });
   if let Err(err) = played {
      write(Level::Info, &format!("hc-camera-sounds: chime did not play ({})", err.name()));
   }
}

struct CameraSounds;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Plays a chime when someone turns their camera on in your call, and another when they turn it off",
   version: "0.1.0",
   author: "HaloCord",
   enabled: false,
)]
impl Plugin for CameraSounds {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(0, Event::VoiceStateUpdate.name(), all)
         .map_err(|err| format!("voice states: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state._hook = Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(user) = id(&json, "user_id") else {
         return;
      };
      let channel = id(&json, "channel_id");
      let video = json.get("self_video").and_then(|inner| inner.boolean());
      let me = current_user();
      let options = Options::load();
      let changed = STATE.with_borrow_mut(|state| {
         if Some(user) == me {
            if state.cameras.call() != channel {
               state.private = id(&json, "guild_id").is_none();
            }
            state.cameras.join(channel);
         }
         let changed = state.cameras.update(user, channel, video)?;
         let wanted = if state.private { options.private } else { options.server };
         (wanted && !(options.skip_me && Some(user) == me)).then_some(changed)
      });
      let volume = logic::volume(options.volume);
      match changed {
         Some(true) => chime(true, volume),
         Some(false) if options.when_off => chime(false, volume),
         _ => {},
      }
   }
}
