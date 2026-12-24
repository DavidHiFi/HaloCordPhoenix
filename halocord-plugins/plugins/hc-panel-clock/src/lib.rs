//! Panel Clock, the "Digital Clock & Date" part of TestCord's Panel Layout: the time and the date
//! in a panel above the account row.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use hcs_logic::time::{
   MONTHS,
   WEEKDAYS,
   civil,
   clock,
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
   ui::{
      Panel,
      UserPanel,
      add_user_panel,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Format {
   #[choice(value = "12", label = "12-Hour (e.g. 3:45 PM)")]
   Twelve,
   #[choice(value = "24", label = "24-Hour (e.g. 15:45)")]
   TwentyFour,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "timeFormat", title = "Time format", description = "12 or 24 hour clock", default = Format::Twelve)]
   format:  Format,
   #[setting(key = "showSeconds", title = "Show seconds", description = "Display seconds", default = true)]
   seconds: bool,
   #[setting(key = "showDate", title = "Show date", description = "Display calendar date", default = true)]
   date:    bool,
}

const TICK: u32 = 1;

thread_local! {
   static PANEL: RefCell<Option<UserPanel>> = const { RefCell::new(None) };
   /// Only the loop carrying this number ticks, so a settings change leaves one loop running.
   static ROUND: Cell<u64> = const { Cell::new(0) };
}

fn face(options: &Options) -> Panel {
   let at = now();
   let time = civil(at.cast_signed(), local_offset(at).unwrap_or(0));
   let short = clock(&time, options.format == Format::TwentyFour);
   Panel {
      image:    None,
      title:    if options.seconds { logic::with_seconds(&short, time.second) } else { short },
      subtitle: if options.date {
         logic::date_line(WEEKDAYS[time.weekday], MONTHS[time.month as usize - 1], time.day)
      } else {
         String::new()
      },
      progress: None,
      buttons:  Vec::new(),
   }
}

fn restart() {
   let round = ROUND.get() + 1;
   ROUND.set(round);
   defer(TICK, round);
}

struct PanelClock;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "Panel Clock: a clean digital clock and calendar date above the account row",
   version: "0.1.0",
   author: "HaloCord (from TestCord's Panel Layout by sirphantom89)",
)]
impl Plugin for PanelClock {
   async fn init() -> Result<(), String> {
      match add_user_panel(Some(&face(&Options::load()))) {
         Ok(panel) => {
            PANEL.set(Some(panel));
            restart();
         },
         Err(err) => write(Level::Warn, &format!("panel-clock: no panel here: {}", err.name())),
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart();
   }

   async fn deferred(_tag: u32, round: u64) {
      let options = Options::load();
      while ROUND.get() == round {
         PANEL.with_borrow(|panel| {
            if let Some(panel) = panel {
               panel.update(Some(&face(&options)));
            }
         });
         sleep(logic::wait_ms(now(), options.seconds)).await;
      }
   }
}
