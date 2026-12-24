mod logic;

use std::cell::Cell;

use sunbird::plugin::{
   host::{
      defer,
      now,
      sleep,
   },
   ui::notify,
};

/// How often the clock is checked.
const CHECK_MS: u32 = 30_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "minutes",
      title = "Remind me every (minutes)",
      description = "How long a stretch lasts before the reminder, 1 to 720",
      default = 60.0
   )]
   minutes: f64,
   #[setting(
      key = "title",
      title = "Reminder title",
      description = "The heading of the reminder",
      default = "Time for a break"
   )]
   title:   String,
   #[setting(
      key = "body",
      title = "Reminder text",
      description = "Under the heading. {time} becomes how long you've been on",
      default = "You've been on Discord for {time}. Stand up, stretch and rest your eyes."
   )]
   body:    String,
   #[setting(
      key = "sticky",
      title = "Keep it up until closed",
      description = "The reminder stays on screen until you close it",
      default = false
   )]
   sticky:  bool,
}

thread_local! {
   static STARTED: Cell<u64> = const { Cell::new(0) };
   static SHOWN: Cell<u64> = const { Cell::new(0) };
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Starts the clock over and begins a fresh checking loop. Older loops see the new
/// generation and stop.
fn restart() {
   STARTED.set(now());
   SHOWN.set(0);
   let generation = GENERATION.get() + 1;
   GENERATION.set(generation);
   defer(0, generation);
}

struct BreakReminder;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Reminds you to take a break after each stretch on Discord. The clock starts over when Discord restarts",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BreakReminder {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if matches!(key, OptionsKey::Minutes) {
         restart();
      }
   }

   async fn deferred(_tag: u32, generation: u64) {
      loop {
         sleep(CHECK_MS).await;
         if GENERATION.get() != generation {
            return;
         }
         let options = Options::load();
         let (started, shown, at) = (STARTED.get(), SHOWN.get(), now());
         if logic::due(started, shown, logic::stretch(options.minutes), at) {
            SHOWN.set(shown + 1);
            let body = options.body.replace("{time}", &logic::spent(started, at));
            notify(&options.title, (!body.is_empty()).then_some(body.as_str()), options.sticky);
         }
      }
   }
}
