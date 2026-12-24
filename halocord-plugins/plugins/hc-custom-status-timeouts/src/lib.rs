//! Custom Status Timeouts (Equicord's CustomStatusTimeouts): more "for how long" choices when you
//! set Online, Idle, Do Not Disturb or Invisible.
//!
//! Phoenix has no hook into its status menu, so the list opens from a clock button by mute and
//! deafen. Durations Discord knows itself go through its `set_status_for` command as they are;
//! that command takes only its own fixed names, so for the extra ones the plugin sets the status
//! with no end, keeps the end time, and puts you back online when it passes, also after a restart.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Extras,
   Preset,
};
use sunbird::plugin::{
   discord_write::command,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Choice,
      Component,
      Mounted,
      Node,
      choose,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showForeverOnTop",
      title = "Show Forever on top",
      description = "Show the Forever option at the top of the list instead of the bottom.",
      default = true
   )]
   show_forever_on_top: bool,
   #[setting(
      key = "extraSeconds",
      title = "Extra seconds",
      description = "Extra seconds to add, separated by a comma (e.g. 5, 10, 30)",
      default = "15, 30, 45"
   )]
   extra_seconds:       String,
   #[setting(
      key = "extraMinutes",
      title = "Extra minutes",
      description = "Extra minutes to add, separated by a comma (e.g. 5, 10, 30)",
      default = "5, 10, 30"
   )]
   extra_minutes:       String,
   #[setting(
      key = "extraHours",
      title = "Extra hours",
      description = "Extra hours to add, separated by a comma (e.g. 2, 4, 6, 12)",
      default = "2, 4, 6, 12"
   )]
   extra_hours:         String,
   #[setting(
      key = "extraDays",
      title = "Extra days",
      description = "Extra days to add, separated by a comma (e.g. 1, 2)",
      default = "1, 2"
   )]
   extra_days:          String,
}

const OPEN: u32 = 1;
const TIMER: u32 = 2;
/// Where the end time of a status the plugin set itself is kept, in milliseconds.
const UNTIL: &str = "until";

const STATUSES: [(&str, &str); 4] = [
   ("online", "Online"),
   ("idle", "Idle"),
   ("dnd", "Do Not Disturb"),
   ("invisible", "Invisible"),
];

thread_local! {
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   /// Bumped to stop a running timer, as when you pick a new status.
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn place_button() {
   BUTTON.set(None);
   let placed = Node::create(OPEN, &Component::Button(Button {
      label:    "Set status for…".to_owned(),
      icon:     Some(Icon::Mana("Clock".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   }))
   .and_then(|node| mount(Slot::AccountActions.name(), &node))
   .inspect_err(|err| write(Level::Info, &format!("hc-custom-status-timeouts: no button: {}", err.name())))
   .ok();
   BUTTON.set(placed);
}

fn row(label: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   None,
      danger: false,
   }
}

async fn set_status(status: &str, duration: &str) -> bool {
   match command("set_status_for".to_owned(), logic::status_args(status, duration)).await {
      Ok(_) => true,
      Err(err) => {
         write(Level::Warn, &format!("hc-custom-status-timeouts: set_status_for: {err}"));
         toast("Couldn't change your status");
         false
      },
   }
}

fn stored_until() -> Option<u64> {
   storage::get(UNTIL).and_then(|text| text.trim().parse().ok())
}

fn start_timer() {
   RUN.set(RUN.get() + 1);
   defer(TIMER, RUN.get());
}

/// Waits for the stored end time, then puts you back online.
async fn timer(run_id: u64) {
   loop {
      if RUN.get() != run_id {
         return;
      }
      let Some(until) = stored_until() else {
         return;
      };
      match logic::wait_ms(until, now()) {
         Some(wait) => sleep(wait).await,
         None => {
            storage::delete(UNTIL);
            set_status("online", "forever").await;
            return;
         },
      }
   }
}

async fn pick() {
   let rows = STATUSES.iter().map(|&(_, label)| row(label)).collect();
   let Some(status) = choose(Some("Set status".to_owned()), None, rows).await else {
      return;
   };
   let Some(&(status, status_label)) = STATUSES.get(status as usize) else {
      return;
   };
   // A new choice replaces any end time the plugin was keeping.
   RUN.set(RUN.get() + 1);
   storage::delete(UNTIL);
   if status == "online" {
      // Discord offers no end time for Online either.
      set_status(status, "forever").await;
      return;
   }
   let options = Options::load();
   let presets: Vec<Preset> = logic::presets(
      &Extras {
         seconds: &options.extra_seconds,
         minutes: &options.extra_minutes,
         hours:   &options.extra_hours,
         days:    &options.extra_days,
      },
      options.show_forever_on_top,
   );
   let rows = presets.iter().map(|preset| row(&preset.label)).collect();
   let Some(index) = choose(Some(status_label.to_owned()), None, rows).await else {
      return;
   };
   let Some(preset) = presets.get(index as usize) else {
      return;
   };
   if let Some(duration) = logic::native(preset.secs) {
      set_status(status, duration).await;
      return;
   }
   let Some(secs) = preset.secs else {
      return;
   };
   if set_status(status, "forever").await {
      let until = now().saturating_add(secs.saturating_mul(1000));
      let _ = storage::set(UNTIL, &until.to_string());
      start_timer();
      toast(&format!("{status_label}, {}", preset.label.to_lowercase()));
   }
}

struct CustomStatusTimeouts;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   enabled: false,
   description: "Adds configurable timeout presets to the status (presence) menu.",
   version: "0.1.0",
   author: "HaloCord (from Equicord's CustomStatusTimeouts by Kiri and thororen)",
)]
impl Plugin for CustomStatusTimeouts {
   async fn init() -> Result<(), String> {
      place_button();
      if stored_until().is_some() {
         start_timer();
      }
      Ok(())
   }

   async fn deferred(tag: u32, id: u64) {
      if tag == TIMER {
         timer(id).await;
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == OPEN && matches!(event, Event::Press) {
         pick().await;
      }
   }
}
