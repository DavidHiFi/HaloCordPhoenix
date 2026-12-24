mod logic;

use std::cell::RefCell;
use std::collections::HashMap;

use sunbird::plugin::{
   host::now,
   log::{
      Level as LogLevel,
      write,
   },
   voice::{
      Level,
      LevelWatch,
      local_volume,
      set_local_volume,
      watch_levels,
   },
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Protection on",
      description = "Mute people who suddenly get very loud in voice, for a short while",
      default = true
   )]
   enabled:   bool,
   #[setting(
      key = "thresholdPercent",
      title = "Trigger level (percent)",
      description = "How loud someone must get, as a share of full volume, from 30 to 99. Higher means only the very loudest trigger it",
      default = 85.0
   )]
   threshold: f64,
   #[setting(
      key = "muteDurationMs",
      title = "Muted for (milliseconds)",
      description = "How long a loud person's sound stays off before it comes back, from 300 to 5000",
      default = 1200.0
   )]
   mute_ms:   f64,
   #[setting(
      key = "cooldownMs",
      title = "Wait between triggers (milliseconds)",
      description = "How long to leave the same person alone after they trigger it, from 250 to 10000",
      default = 2000.0
   )]
   cooldown:  f64,
   #[setting(
      key = "showToasts",
      title = "Say when it mutes someone",
      description = "Show a short note each time someone is muted for being too loud",
      default = true
   )]
   toasts:    bool,
   #[setting(
      key = "verboseLogs",
      title = "Detailed notes in the log",
      description = "Write each trigger and restore to HaloCord's log as well",
      default = false
   )]
   verbose:   bool,
}

const LEVELS: u32 = 1;
/// Watch ten times a second: often enough to catch a shout and to put sound
/// back within a tenth of a second of the mute running out.
const FPS: u32 = 10;

#[derive(Default)]
struct State {
   watch:    Option<LevelWatch>,
   /// A person whose sound is off: their volume to put back, and when.
   muted:    HashMap<u64, (u32, u64)>,
   triggers: HashMap<u64, u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn sync_watch(options: &Options) {
   STATE.with_borrow_mut(|state| {
      if options.enabled && state.watch.is_none() {
         match watch_levels(LEVELS, FPS, false) {
            Ok(watch) => state.watch = Some(watch),
            Err(err) => write(LogLevel::Info, &format!("hc-decibel-limiter: no level watch: {}", err.name())),
         }
      }
   });
}

async fn restore(user: u64, volume: u32, options: &Options) {
   if set_local_volume(user, volume).await.is_ok() && options.verbose {
      write(LogLevel::Info, &format!("hc-decibel-limiter: sound back for {user}: {volume}"));
   }
}

/// Puts every muted person's sound back and forgets them, for expiry, for
/// leaving voice, and for the protection being switched off.
async fn restore_all(options: &Options) {
   let held: Vec<(u64, u32)> = STATE.with_borrow_mut(|state| {
      state.muted.drain().map(|(user, (volume, _until))| (user, volume)).collect()
   });
   for (user, volume) in held {
      restore(user, volume, options).await;
   }
}

async fn restore_expired(at: u64, options: &Options) {
   let held: Vec<(u64, u32)> = STATE.with_borrow_mut(|state| {
      let expired: Vec<u64> = state
         .muted
         .iter()
         .filter(|(_, (_, until))| *until <= at)
         .map(|(user, _)| *user)
         .collect();
      expired.into_iter().filter_map(|user| state.muted.remove(&user).map(|(volume, _)| (user, volume))).collect()
   });
   for (user, volume) in held {
      restore(user, volume, options).await;
   }
}

struct DecibelLimiter;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [voice],
   description: "Mutes anyone suddenly shouting in voice for a moment, then puts their sound back",
   version: "0.1.0",
   author: "DavidHiFi (from TestCord's DecibelLimiter)",
   enabled: false,
)]
impl Plugin for DecibelLimiter {
   async fn init() -> Result<(), String> {
      sync_watch(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Enabled {
         if options.enabled {
            sync_watch(&options);
         } else {
            restore_all(&options).await;
            STATE.with_borrow_mut(|state| state.watch = None);
         }
      }
   }

   async fn voice_levels(_tag: u32, levels: Vec<Level>) {
      let options = Options::load();
      if !options.enabled {
         return;
      }
      let at = now();
      if levels.is_empty() {
         restore_all(&options).await;
         return;
      }
      restore_expired(at, &options).await;
      let at_level = logic::threshold(options.threshold);
      let mute_for = logic::duration(options.mute_ms, 300, 5000, 1200);
      let cooldown = logic::duration(options.cooldown, 250, 10000, 2000);
      for level in levels {
         if level.mine || level.from_stream {
            continue;
         }
         let Some(peak) = logic::loud(level.db, at_level) else {
            continue;
         };
         let user = level.user;
         let triggered = STATE.with_borrow_mut(|state| {
            let last = state.triggers.get(&user).copied().unwrap_or(0);
            if logic::cooldown_ok(last, at, cooldown) {
               state.triggers.insert(user, at);
               true
            } else {
               false
            }
         });
         if !triggered {
            continue;
         }
         let already = STATE.with_borrow(|state| state.muted.get(&user).map(|(volume, _)| *volume));
         let saved = match already {
            Some(volume) => volume,
            None => local_volume(user).await.unwrap_or(100),
         };
         STATE.with_borrow_mut(|state| {
            state.muted.insert(user, (saved, at + mute_for));
         });
         if set_local_volume(user, 0).await.is_err() {
            STATE.with_borrow_mut(|state| {
               state.muted.remove(&user);
            });
            continue;
         }
         if options.verbose {
            write(LogLevel::Info, &format!("hc-decibel-limiter: peak {peak}% on {user}, sound off"));
         }
         if options.toasts {
            toast(&format!("Decibel Limiter: peak {peak}% detected, sound muted"));
         }
      }
   }
}
