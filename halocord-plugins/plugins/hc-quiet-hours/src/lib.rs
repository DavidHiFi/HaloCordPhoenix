//! Quiet Hours, from TestCord: silences Discord's sounds during a time window you set. Pop-up
//! notifications still show.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "start", title = "Start", description = "Quiet hours start (24h hour, 0-23)", default = 23.0)]
   start: f64,
   #[setting(key = "end", title = "End", description = "Quiet hours end (24h hour, 0-23)", default = 8.0)]
   end:   f64,
}

const TICK: u32 = 1;

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
   /// Only the loop carrying this number runs, so a settings change leaves one loop.
   static ROUND: Cell<u64> = const { Cell::new(0) };
}

/// Holds Discord's sounds at zero inside the window and lets go outside it.
fn apply(options: &Options, at: u64, offset: i32) {
   let hour = logic::local_hour(at, offset);
   let quiet = logic::quiet(hour, logic::hour(options.start), logic::hour(options.end));
   let holding = HELD.with_borrow(Option::is_some);
   if quiet == holding {
      return;
   }
   if !quiet {
      HELD.set(None);
      return;
   }
   match take(&sunbird_sdk::sound_volume(0)) {
      Ok(held) => HELD.set(Some(held)),
      Err(err) => write(Level::Warn, &format!("quiet-hours: sounds stay on: {}", err.name())),
   }
}

fn restart() {
   let round = ROUND.get() + 1;
   ROUND.set(round);
   defer(TICK, round);
}

struct QuietHours;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "Silences notification sounds during a time window you set (e.g. 23:00-08:00). Visual notifications still show.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's QuietHours by Sharp)",
)]
impl Plugin for QuietHours {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart();
   }

   async fn deferred(_tag: u32, round: u64) {
      while ROUND.get() == round {
         let at = now();
         let offset = local_offset(at).unwrap_or(0);
         apply(&Options::load(), at, offset);
         sleep(logic::wait_ms(at, offset)).await;
      }
   }
}
