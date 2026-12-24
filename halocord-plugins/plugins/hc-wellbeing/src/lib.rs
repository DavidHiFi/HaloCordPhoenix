mod logic;

use std::cell::RefCell;

use logic::Day;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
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
      local_offset,
      now,
      sleep,
   },
   json::Value as Json,
   log::{
      Level,
      write,
   },
   storage,
   types::Place,
   ui::notify,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "breakReminders",
      title = "Break reminders",
      description = "A gentle nudge to stretch after a long stretch on Discord",
      default = true
   )]
   reminders:  bool,
   #[setting(
      key = "breakInterval",
      title = "Nudge after (minutes)",
      description = "How long Discord is open without a pause before the nudge, 15 to 240",
      default = 90.0
   )]
   interval:   f64,
   #[setting(
      key = "dailyGoalMin",
      title = "Daily goal (minutes)",
      description = "A soft daily time goal, only a note and never a limit. 0 is no goal",
      default = 0.0
   )]
   goal:       f64,
   #[setting(
      key = "pauseWhenIdle",
      title = "Pause while away",
      description = "Stop counting while Discord shows you as idle. Off if you pick Idle yourself",
      default = true
   )]
   pause_idle: bool,
   #[setting(
      key = "breakStatus",
      title = "Do Not Disturb on a break",
      description = "/break switches your status to Do Not Disturb and puts it back after",
      default = true
   )]
   break_dnd:  bool,
}

const MESSAGE: u32 = 0;
const SESSIONS: u32 = 1;
const READY: u32 = 2;

const REPORT: u32 = 10;
const BREAK: u32 = 11;
const CANCEL: u32 = 12;

/// Deferred tags. A break's id is its generation, so a newer break or a cancel retires it.
const TICK: u32 = 20;
const BREAK_END: u32 = 21;

const KEY: &str = "days";
const MINUTE_MS: u32 = 60_000;

#[derive(Default)]
struct State {
   days:       Vec<Day>,
   watch:      Vec<Subscription>,
   commands:   Vec<Command>,
   idle:       bool,
   status:     Option<String>,
   continuous: u64,
   goal_said:  Option<i64>,
   /// The status to put back when the break ends.
   restore:    Option<String>,
   generation: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn day_now() -> i64 {
   let at = now();
   logic::day_of(at, local_offset(at).unwrap_or(0))
}

fn load() -> Vec<Day> {
   let Some(saved) = storage::get(KEY).and_then(|text| Json::parse(&text)) else {
      return Vec::new();
   };
   saved
      .items()
      .iter()
      .filter_map(|row| {
         let cells: Vec<u64> = row.items().iter().filter_map(Json::unsigned).collect();
         let [day, minutes, messages, sessions] = cells[..] else {
            return None;
         };
         Some(Day { day: i64::try_from(day).ok()?, minutes, messages, sessions })
      })
      .collect()
}

fn save() {
   let text = STATE.with_borrow(|state| logic::encode(&state.days));
   if let Err(err) = storage::set(KEY, &text) {
      write(Level::Warn, &format!("wellbeing: saving failed: {}", err.name()));
   }
}

fn bump(change: impl FnOnce(&mut Day)) {
   let day = day_now();
   STATE.with_borrow_mut(|state| change(logic::today(&mut state.days, day)));
   save();
}

/// The combined session's status, else the first one's.
fn status_of(sessions: &[Json]) -> Option<String> {
   let pick = sessions
      .iter()
      .find(|session| session.get("session_id").and_then(|id| id.text()).as_deref() == Some("all"))
      .or_else(|| sessions.first())?;
   pick.get("status")?.text()
}

async fn set_status(status: &str) -> Result<(), String> {
   let args = format!(r#"{{"key":"status.status","value":"{status}"}}"#);
   command("set_setting".to_owned(), args).await.map(|_| ())
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
fn minutes(value: f64, low: f64, high: f64) -> u64 {
   value.clamp(low, high).round() as u64
}

/// One minute of Discord being open.
fn tick() {
   let options = Options::load();
   let counting = STATE.with_borrow(|state| !(options.pause_idle && state.idle));
   if !counting {
      STATE.with_borrow_mut(|state| state.continuous = 0);
      return;
   }
   bump(|day| day.minutes += 1);
   let interval = minutes(options.interval, 15.0, 240.0);
   let goal = minutes(options.goal, 0.0, 1440.0);
   let today = day_now();
   let (nudge, reached) = STATE.with_borrow_mut(|state| {
      state.continuous += 1;
      let nudge = options.reminders && state.continuous >= interval;
      if nudge {
         state.continuous = 0;
      }
      let spent = state.days.last().map_or(0, |day| day.minutes);
      let reached = goal > 0 && spent >= goal && state.goal_said != Some(today);
      if reached {
         state.goal_said = Some(today);
      }
      (nudge, reached)
   });
   if nudge {
      let spent = logic::duration(interval);
      let body = format!("{spent} on Discord. Time to stretch and have some water.");
      notify("Time for a break", Some(&body), false);
   }
   if reached {
      notify("Daily goal reached", Some("Only a note, never a limit."), false);
   }
}

async fn take_break(length: u64) -> String {
   let options = Options::load();
   let generation = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.continuous = 0;
      state.generation
   });
   defer(BREAK_END, length * 60 + generation * 1_000_000);
   if !options.break_dnd {
      let length = logic::duration(length);
      return format!("Break started: {length}. You'll get a note when it ends.");
   }
   let before = STATE.with_borrow(|state| state.restore.clone().or_else(|| state.status.clone()));
   match set_status("dnd").await {
      Ok(()) => {
         let before = before.unwrap_or_else(|| "online".to_owned());
         STATE.with_borrow_mut(|state| state.restore = Some(before));
         format!(
            "Break started: {}. Do Not Disturb is on until it ends.",
            logic::duration(length)
         )
      },
      Err(err) => format!("Break started, but the status could not change ({err})."),
   }
}

async fn end_break(note: bool) -> String {
   let restore = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.restore.take()
   });
   if let Some(status) = restore
      && let Err(err) = set_status(&status).await
   {
      return format!("The break is over, but your status could not go back ({err}).");
   }
   if note {
      notify("Break over", Some("Welcome back."), false);
   }
   "Break cancelled.".to_owned()
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

struct Wellbeing;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "A private record of your time on Discord, with gentle break nudges",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Wellbeing {
   async fn init() -> Result<(), String> {
      let watch = [(MESSAGE, "MESSAGE_CREATE"), (SESSIONS, "SESSIONS_REPLACE"), (READY, "READY")]
         .into_iter()
         .map(|(tag, event)| {
            let all = Filter { channel: None, guild: None, author: None };
            subscribe(tag, event, all)
         })
         .collect::<Result<Vec<_>, _>>()
         .map_err(|err| format!("{err:?}"))?;
      let length =
         parameter("minutes", "How long, 5 to 240 (15 if left out)", ParameterKind::Integer, false);
      let commands = vec![
         declare(REPORT, "wellbeing", "Your time on Discord over the last week", None, &[]),
         declare(BREAK, "break", "Take a break, with Do Not Disturb on", None, &[length]),
         declare(CANCEL, "breakcancel", "End the break and put your status back", None, &[]),
      ]
      .into_iter()
      .collect::<Result<Vec<_>, _>>()
      .map_err(|err| format!("{err:?}"))?;
      let days = load();
      STATE.with_borrow_mut(|state| {
         state.days = days;
         state.watch = watch;
         state.commands = commands;
      });
      bump(|day| day.sessions += 1);
      defer(TICK, 0);
      Ok(())
   }

   async fn deferred(tag: u32, id: u64) {
      if tag == TICK {
         loop {
            sleep(MINUTE_MS).await;
            tick();
         }
      }
      let (length, generation) = (id % 1_000_000, id / 1_000_000);
      for _ in 0..length {
         sleep(MINUTE_MS).await;
         if STATE.with_borrow(|state| state.generation) != generation {
            return;
         }
      }
      end_break(true).await;
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         MESSAGE => {
            if current_user().is_some_and(|me| payload.author() == Some(me)) {
               bump(|day| day.messages += 1);
            }
         },
         SESSIONS | READY => {
            let json = payload.json();
            let sessions = if tag == READY {
               json.get("sessions").map(|list| list.items()).unwrap_or_default()
            } else {
               json.items()
            };
            if let Some(status) = status_of(&sessions) {
               STATE.with_borrow_mut(|state| {
                  state.idle = status == "idle";
                  state.status = Some(status);
               });
            }
         },
         _ => {},
      }
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let reply = match tag {
         BREAK => {
            let length = arguments.iter().find_map(|argument| match argument.value {
               Value::Integer(value) => u64::try_from(value.clamp(5, 240)).ok(),
               _ => None,
            });
            take_break(length.unwrap_or(15)).await
         },
         CANCEL => end_break(false).await,
         _ => {
            let goal = minutes(Options::load().goal, 0.0, 1440.0);
            let today = day_now();
            STATE.with_borrow(|state| logic::report(&logic::recent(&state.days, today, 7), goal))
         },
      };
      Outcome::Reply(reply)
   }
}
