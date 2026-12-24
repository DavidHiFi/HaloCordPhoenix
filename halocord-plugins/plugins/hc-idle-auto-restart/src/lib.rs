//! Equicord's IdleAutoRestart. The keyboard and mouse clock is the whole machine's, so it restarts
//! only once nobody is using the computer, where the original watched Discord's own window.

mod logic;

use std::cell::Cell;

use sunbird::plugin::{
   appearance::restart,
   host::{
      defer,
      now,
      sleep,
   },
   log::{
      Level,
      write,
   },
   storage,
   ui::seconds_since_input,
   voice::{
      VoiceError,
      state,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Restart when idle",
      description = "Enable automatic restart after idle",
      default = true
   )]
   on:      bool,
   #[setting(
      key = "idleMinutes",
      title = "Idle minutes",
      description = "Minutes of inactivity before restarting (when not in VC). 5 to 120",
      default = 30.0
   )]
   minutes: f64,
}

const CHECK_MS: u32 = 30_000;
/// When the last restart happened, so one long absence restarts Discord once.
const LAST: &str = "lastRestart";

thread_local! {
   static STARTED: Cell<u64> = const { Cell::new(0) };
}

/// Whether the account is in a call. A voice engine that can't be asked counts as a call, so a
/// call is never cut off.
async fn in_voice() -> bool {
   match state().await {
      Ok(state) => state.connected,
      Err(VoiceError::NotConnected) => false,
      Err(_) => true,
   }
}

async fn check() {
   let options = Options::load();
   if !options.on {
      return;
   }
   let Ok(idle) = seconds_since_input() else {
      return;
   };
   let last = storage::get(LAST).and_then(|text| text.trim().parse().ok()).unwrap_or(0);
   if !logic::due(now(), idle, STARTED.get(), last, logic::minutes(options.minutes)) || in_voice().await {
      return;
   }
   if let Err(err) = storage::set(LAST, &now().to_string()) {
      // Without the mark it would restart again and again, so it doesn't restart at all.
      write(Level::Warn, &format!("hc-idle-auto-restart: not restarting: {}", err.name()));
      return;
   }
   if let Err(err) = restart() {
      write(Level::Warn, &format!("hc-idle-auto-restart: could not restart: {err:?}"));
   }
}

struct IdleAutoRestart;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [voice],
   description: "Restarts Discord after you have been away for a while, but never while you are in voice",
   version: "0.1.0",
   author: "HaloCord (from Equicord's IdleAutoRestart by SteelTech)",
   enabled: false,
)]
impl Plugin for IdleAutoRestart {
   async fn init() -> Result<(), String> {
      seconds_since_input().map_err(|err| format!("idle time cannot be read in this build: {}", err.name()))?;
      STARTED.set(now());
      defer(0, 0);
      Ok(())
   }

   async fn deferred(_tag: u32, _id: u64) {
      loop {
         sleep(CHECK_MS).await;
         check().await;
      }
   }
}
