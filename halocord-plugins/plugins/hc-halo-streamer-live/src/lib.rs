//! Streamer Mode on Go Live (Vencord's StreamerModeOnStream idea): Streamer Mode turns on when
//! Halo goes live and off when he stops. Phoenix's own Streamer Mode turns on only for OBS.
//!
//! It holds Sunbird's `streamer-mode` switch while he is live. A Sunbird without that switch
//! answers `not-found-in-this-build`, and the plugin says it needs the newer Sunbird build
//! instead of failing.
mod logic;

use std::cell::RefCell;

use logic::Turn;
use sunbird::plugin::{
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
   },
   json::Value,
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
   ui::{
      UiError,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onLive",
      title = "Streamer Mode while you're live",
      description = "Turns Discord's Streamer Mode on when you go live and back off when you stop",
      default = true
   )]
   on_live: bool,
   #[setting(
      key = "notify",
      title = "Say when it changes",
      description = "A short note when Streamer Mode turns on and off with your stream",
      default = true
   )]
   notify:  bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Voice,
   Start,
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   live:    bool,
   held:    Option<Held>,
   /// This Sunbird refused during this stream: not asked again until the next one.
   refused: bool,
   /// "Needs the newer Sunbird build" was already said since the plugin started.
   told:    bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn say(level: Level, text: &str) {
   write(level, &format!("streamer-live: {text}"));
}

fn id(json: &Value, field: &str) -> Option<u64> {
   let value = json.get(field)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// Turns Streamer Mode on or off to match the stream.
fn apply() {
   let options = Options::load();
   let (live, holding, refused) = STATE.with_borrow(|state| (state.live, state.held.is_some(), state.refused));
   match logic::turn(live, options.on_live, holding, refused) {
      Turn::Stay => {},
      Turn::On => match take(logic::TWEAK) {
         Ok(held) => {
            STATE.with_borrow_mut(|state| state.held = Some(held));
            say(Level::Info, "you went live: Streamer Mode on");
            if options.notify {
               toast("You're live: Streamer Mode on");
            }
         },
         Err(err) => {
            let first = STATE.with_borrow_mut(|state| {
               state.refused = true;
               !std::mem::replace(&mut state.told, true)
            });
            if first {
               let why = if matches!(err, UiError::NotFoundInThisBuild) {
                  "needs the newer HaloCord build (this one has no Streamer Mode switch for plugins)".to_owned()
               } else {
                  format!("HaloCord refused it ({})", err.name())
               };
               say(Level::Warn, &format!("you went live, but Streamer Mode {why}"));
               if options.notify {
                  toast("Streamer Mode on Go Live needs the newer HaloCord build");
               }
            }
         },
      },
      Turn::Off => {
         // Dropping the hold lets Streamer Mode go back to Discord's own setting.
         STATE.with_borrow_mut(|state| state.held = None);
         say(Level::Info, "Streamer Mode off: your stream ended");
         if options.notify {
            toast("Stream over: Streamer Mode off");
         }
      },
   }
}

fn take_live(live: bool) {
   STATE.with_borrow_mut(|state| {
      if !live {
         state.refused = false;
      }
      state.live = live;
   });
   apply();
}

struct StreamerLive;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   description: "Streamer Mode on Go Live: Streamer Mode turns on when you go live and off when you stop",
   version: "0.1.0",
   author: "Halo",
   tags: Hook,
)]
impl Plugin for StreamerLive {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let voice = subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all)
         .map_err(|err| format!("VOICE_STATE_UPDATE: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.hooks = vec![voice]);
      defer(Hook::Start.into(), 0);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      apply();
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag != Hook::Voice {
         return;
      }
      let json = payload.json();
      let me = current_user().unwrap_or(0);
      let channel = id(&json, "channel_id").is_some();
      let stream = json.get("self_stream").and_then(|stream| stream.boolean());
      if let Some(live) = logic::own_live(id(&json, "user_id"), me, channel, stream) {
         take_live(live);
      }
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Start {
         return;
      }
      // Switched on mid-stream: Phoenix's own voice state says whether he is live now. Commands
      // never run from a gateway hook, so this runs here (`voice_state` answers from the cache).
      if let Ok(reply) = command("voice_state".to_owned(), "{}".to_owned()).await
         && let Some(json) = Value::parse(&reply)
      {
         let channel = id(&json, "channel_id").is_some();
         // Phoenix's reply names it `streaming` (HaloBridge reads the same field).
         let stream = ["streaming", "self_stream"]
            .iter()
            .any(|field| json.get(field).and_then(|stream| stream.boolean()) == Some(true));
         if channel && stream {
            take_live(true);
         }
      }
   }
}
