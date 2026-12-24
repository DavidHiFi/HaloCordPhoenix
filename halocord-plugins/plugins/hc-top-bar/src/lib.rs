mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::DateStyle;
use sunbird::plugin::{
   discord::get,
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   ui::{
      Panel,
      UserPanel,
      add_user_panel,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Hours {
   #[choice(value = "24h", label = "24 hour")]
   TwentyFour,
   #[choice(value = "12h", label = "12 hour")]
   Twelve,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Dates {
   #[choice(value = "short", label = "Dec 11, 2026")]
   Short,
   #[choice(value = "dayMonth", label = "Fri 11 Dec")]
   DayMonth,
   #[choice(value = "monthDay", label = "Fri, Dec 11")]
   MonthDay,
   #[choice(value = "iso", label = "2026-12-11")]
   Iso,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showClock", title = "Clock", description = "Show the time", default = true)]
   clock:     bool,
   #[setting(
      key = "showSeconds",
      title = "Seconds",
      description = "Show seconds on the clock. Off, the panel only redraws once a minute",
      default = false
   )]
   seconds:   bool,
   #[setting(
      key = "timeFormat",
      title = "Time format",
      description = "24 or 12 hour time",
      default = Hours::Twelve
   )]
   hours:     Hours,
   #[setting(key = "showDate", title = "Date", description = "Show today's date", default = true)]
   date:      bool,
   #[setting(
      key = "dateFormat",
      title = "Date format",
      description = "How the date is written",
      default = Dates::Short
   )]
   dates:     Dates,
   #[setting(
      key = "showPing",
      title = "Response time",
      description = "Show how long Discord takes to answer a small request",
      default = true
   )]
   ping:      bool,
   #[setting(
      key = "pingSeconds",
      title = "Check response time every (seconds)",
      description = "How often the response time is measured",
      default = 30.0
   )]
   ping_every: f64,
   #[setting(
      key = "separator",
      title = "Separator",
      description = "What goes between the date and the response time",
      default = " · "
   )]
   separator: String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Tick,
}

thread_local! {
   static PANEL: RefCell<Option<UserPanel>> = const { RefCell::new(None) };
   /// Bumped on every restart so an older loop sees it is stale and ends.
   static RUN: Cell<u64> = const { Cell::new(0) };
   static PING: Cell<Option<u64>> = const { Cell::new(None) };
   static PINGED_AT: Cell<u64> = const { Cell::new(0) };
}

fn draw(options: &Options) -> Option<Panel> {
   let at = now();
   let offset = local_offset(at).unwrap_or(0);
   let time = if options.clock {
      logic::clock(at, offset, options.hours == Hours::Twelve, options.seconds)
   } else {
      String::new()
   };
   let date = if options.date {
      let style = match options.dates {
         Dates::Short => DateStyle::Short,
         Dates::DayMonth => DateStyle::DayMonth,
         Dates::MonthDay => DateStyle::MonthDay,
         Dates::Iso => DateStyle::Iso,
      };
      logic::date(at, offset, style)
   } else {
      String::new()
   };
   let ping = if options.ping { logic::ping(PING.get()) } else { String::new() };
   let (title, subtitle) = if time.is_empty() {
      (date, ping)
   } else {
      (time, logic::join(&[date, ping], &options.separator))
   };
   if title.is_empty() && subtitle.is_empty() {
      return None;
   }
   Some(Panel { image: None, title, subtitle, progress: None, buttons: Vec::new() })
}

fn show(panel: Option<&Panel>) {
   PANEL.with_borrow_mut(|shown| match shown {
      Some(shown) => shown.update(panel),
      None if panel.is_some() => *shown = add_user_panel(panel).ok(),
      None => {},
   });
}

/// Starts a fresh drawing loop and ends any older one.
fn restart() {
   let run = RUN.get() + 1;
   RUN.set(run);
   PINGED_AT.set(0);
   defer(Hook::Tick.into(), run);
}

async fn measure() {
   let start = now();
   let answered = get("/gateway".to_owned()).await.is_ok_and(|reply| reply.status < 500);
   PING.set(answered.then(|| now().saturating_sub(start)));
   PINGED_AT.set(now());
}

struct TopBar;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_read],
   description: "A panel above your name with a live clock, the date and Discord's response time",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TopBar {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart();
   }

   async fn deferred(_tag: Hook, id: u64) {
      while RUN.get() == id {
         let options = Options::load();
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
         let every = (options.ping_every.clamp(5.0, 3600.0) * 1000.0) as u64;
         if options.ping && now().saturating_sub(PINGED_AT.get()) >= every {
            measure().await;
            if RUN.get() != id {
               return;
            }
         }
         let panel = draw(&options);
         show(panel.as_ref());
         if panel.is_none() {
            return;
         }
         let mut wait = logic::until_tick(now(), options.clock && options.seconds);
         if options.ping {
            let due = every.saturating_sub(now().saturating_sub(PINGED_AT.get()));
            wait = wait.min(u32::try_from(due).unwrap_or(u32::MAX).max(50));
         }
         sleep(wait).await;
      }
   }
}
