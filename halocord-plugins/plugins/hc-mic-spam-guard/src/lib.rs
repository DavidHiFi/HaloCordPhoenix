//! MicSpamGuard from TestCord: mutes people who stay extremely loud in your call until they are
//! quiet again, and can even out everyone's volume. Only what you hear changes.
//!
//! Levels come from the voice engine's own watch, so nothing runs outside a call. The button in
//! the account row opens the original's live levels window, with Ignore, Unmute, Restore and
//! Resume for each person. Every volume it changes is kept on disk until it is put back, so a
//! restart mid-call leaves nobody quiet.

mod logic;

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Config,
   Guard,
   Note,
   Standing,
};
use sunbird::plugin::{
   host::now,
   log::{
      Level as LogLevel,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Progress,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      mount,
      notify,
      open_dialog,
      open_sunbird_settings,
      toast,
   },
   voice::{
      Level,
      LevelWatch,
      local_mute,
      local_volume,
      set_local_volume,
      watch_levels,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Unmute {
   #[choice(value = "0", label = "Off (stay muted)")]
   Off,
   #[choice(value = "3", label = "3 seconds")]
   Three,
   #[choice(value = "5", label = "5 seconds")]
   Five,
   #[choice(value = "10", label = "10 seconds")]
   Ten,
   #[choice(value = "30", label = "30 seconds")]
   Thirty,
   #[choice(value = "60", label = "1 minute")]
   Minute,
   #[choice(value = "120", label = "2 minutes")]
   TwoMinutes,
   #[choice(value = "300", label = "5 minutes")]
   FiveMinutes,
}

impl Unmute {
   const fn ms(self) -> u64 {
      match self {
         Self::Off => 0,
         Self::Three => 3000,
         Self::Five => 5000,
         Self::Ten => 10_000,
         Self::Thirty => 30_000,
         Self::Minute => 60_000,
         Self::TwoMinutes => 120_000,
         Self::FiveMinutes => 300_000,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Response {
   #[choice(value = "150", label = "Fast")]
   Fast,
   #[choice(value = "250", label = "Balanced")]
   Balanced,
   #[choice(value = "400", label = "Gentle")]
   Gentle,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Detail {
   #[choice(value = "standard", label = "Standard")]
   Standard,
   #[choice(value = "verbose", label = "Verbose")]
   Verbose,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Enabled",
      description = "Protect the call from extreme loudness and balance voice volumes",
      default = true
   )]
   enabled:        bool,
   #[setting(
      key = "autoMute",
      title = "Extreme loudness protection",
      description = "Temporarily mute sustained extreme loudness. Works alongside dynamic volume",
      default = true
   )]
   auto_mute:      bool,
   #[setting(
      key = "threshold",
      title = "Extreme loudness threshold",
      description = "From 90 to 100. Only levels above this point can trigger a mute. Higher means more extreme. Everyday loud voices are handled by dynamic volume",
      default = 98.0
   )]
   threshold:      f64,
   #[setting(
      key = "sensitivity",
      title = "Mute sensitivity",
      description = "From 1 to 10. Higher reacts sooner. Lower requires more extreme samples in a row. A normal or quiet sample resets the count",
      default = 5.0
   )]
   sensitivity:    f64,
   #[setting(
      key = "autoUnmute",
      title = "Auto unmute",
      description = "How long quiet audio or inactivity must continue before volume returns smoothly to 100%. New loud audio cancels recovery. Off requires manual restore",
      default = Unmute::Ten
   )]
   auto_unmute:    Unmute,
   #[setting(
      key = "dynamicUserVolume",
      title = "Dynamic user volume",
      description = "Automatically turn loud people down and quiet people up. Volumes change smoothly and return to your manual settings during silence",
      default = false
   )]
   dynamic:        bool,
   #[setting(
      key = "dynamicTarget",
      title = "Voice level",
      description = "From 55 to 75. Desired voice level on the meter. Higher keeps voices louder; lower reduces them more. Start at 65",
      default = 65.0
   )]
   target:         f64,
   #[setting(
      key = "dynamicMaxReduction",
      title = "Maximum volume reduction",
      description = "From 3 to 18. Limit how far loud voices can turn down from your manual volume. 6 is mild, 12 is moderate, 18 is strong",
      default = 12.0
   )]
   max_reduction:  f64,
   #[setting(
      key = "dynamicMaxBoost",
      title = "Maximum quiet voice boost",
      description = "From 0 to 12. Limit how much quiet voices turn up. 6 allows about twice the gain, with a 200% slider ceiling. 0 disables boosting",
      default = 6.0
   )]
   max_boost:      f64,
   #[setting(
      key = "dynamicResponse",
      title = "Response speed",
      description = "How smoothly volume changes after a voice sample arrives. Balanced is recommended. Discord's incoming samples still limit reaction time",
      default = Response::Balanced
   )]
   response:       Response,
   #[setting(
      key = "ignoreFriends",
      title = "Ignore friends",
      description = "Exclude friends from muting and automatic volume changes",
      default = true
   )]
   ignore_friends: bool,
   #[setting(
      key = "notify",
      title = "Notify",
      description = "Show a notice when someone is muted or restored",
      default = true
   )]
   notify:         bool,
   #[setting(
      key = "notificationMode",
      title = "Notification detail",
      description = "Standard shows mutes and restores. Verbose adds balancing changes and explains each action",
      default = Detail::Standard
   )]
   detail:         Detail,
}

const LEVELS: u32 = 0;
const OPEN: u32 = 1;
const WINDOW: u32 = 2;
const TOGGLE: u32 = 3;
const SETTINGS: u32 = 4;
const RESTORE_ALL: u32 = 5;
const UNMUTE_ALL: u32 = 6;
/// Row buttons: this plus four for each person in the window, one per [`RowAction`].
const ROWS: u32 = 1000;

/// Five looks a second carry the fades. Discord itself takes a new reading about once a second.
const FPS: u32 = 5;

const IGNORED: &str = "ignored";
const HELD: &str = "held";

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><path d="M10 3.2a2.8 2.8 0 0 1 2.8 2.8v5.2a2.8 2.8 0 0 1-5.6 0V6A2.8 2.8 0 0 1 10 3.2Z" fill="currentColor"/><path d="M5.4 11.2a4.6 4.6 0 0 0 9.2 0" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M10 15.9v2.7" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M7.6 18.6h4.8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><rect x="16.8" y="13.6" width="1.7" height="5" rx="0.85" fill="currentColor"/><rect x="19.3" y="10.9" width="1.7" height="7.7" rx="0.85" fill="currentColor"/></svg>"#;

#[derive(Clone, Copy)]
enum RowAction {
   Ignore,
   Unmute,
   Restore,
   Resume,
}

impl RowAction {
   const fn of(tag: u32) -> Self {
      match tag % 4 {
         0 => Self::Ignore,
         1 => Self::Unmute,
         2 => Self::Restore,
         _ => Self::Resume,
      }
   }
}

#[derive(Clone)]
struct Who {
   name:   String,
   bot:    bool,
   friend: bool,
}

/// One person's row: their level text and bar, updated in place.
struct Row {
   level: Node,
   bar:   Option<Node>,
}

struct Window {
   _dialog: Mounted,
   root:    Node,
   body:    Node,
   rows:    Vec<Row>,
   /// What the rows were built from, levels aside, so a level change never rebuilds them.
   shown:   Vec<Standing>,
   ignored: Vec<u64>,
   on:      bool,
}

#[derive(Default)]
struct State {
   watch:   Option<LevelWatch>,
   guard:   Guard,
   people:  HashMap<u64, Who>,
   ignored: Vec<u64>,
   saved:   Vec<(u64, u32)>,
   window:  Option<Window>,
   button:  Option<(Node, Mounted)>,
   /// Who each row button in the window acts on.
   rows:    Vec<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   /// One look at a time: the voice engine answers while the next levels arrive.
   static BUSY: Flag<bool> = const { Flag::new(false) };
}

fn config(options: &Options) -> Config {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "between 90 and 100")]
   let threshold = logic::within(options.threshold, 90.0, 100.0, 98.0) as u32;
   Config {
      auto_mute: options.auto_mute,
      threshold,
      needed: logic::needed(options.sensitivity),
      unmute_ms: options.auto_unmute.ms(),
      dynamic: options.dynamic,
      target: logic::within(options.target, 55.0, 75.0, 65.0),
      max_reduction: logic::within(options.max_reduction, 3.0, 18.0, 12.0),
      max_boost: logic::within(options.max_boost, 0.0, 12.0, 6.0),
      response: match options.response {
         Response::Fast => 150.0,
         Response::Balanced => 250.0,
         Response::Gentle => 400.0,
      },
   }
}

async fn first(query: &str, key: String) -> Option<Vec<Cell>> {
   sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()
}

/// Reads who `user` is from the cache, once for each time they join.
async fn who(user: u64) -> Who {
   if let Some(who) = STATE.with_borrow(|state| state.people.get(&user).cloned()) {
      return who;
   }
   let key = format!("{user:020}");
   let found = first(
      "SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), json_extract(CAST(v AS TEXT), \
       '$.username')), coalesce(json_extract(CAST(v AS TEXT), '$.bot'), 0) FROM users WHERE k = ?",
      key.clone(),
   )
   .await
   .unwrap_or_default();
   let name = match found.first() {
      Some(Cell::Text(name)) if !name.is_empty() => name.clone(),
      _ => user.to_string(),
   };
   let bot = matches!(found.get(1), Some(Cell::Integer(1)));
   let friend = first("SELECT json_extract(CAST(v AS TEXT), '$.type') FROM relationships WHERE k = ?", key)
      .await
      .is_some_and(|row| matches!(row.first(), Some(Cell::Integer(1))));
   let who = Who { name, bot, friend };
   STATE.with_borrow_mut(|state| state.people.insert(user, who.clone()));
   who
}

fn sync_watch(options: &Options) {
   STATE.with_borrow_mut(|state| {
      if !options.enabled {
         state.watch = None;
      } else if state.watch.is_none() {
         match watch_levels(LEVELS, FPS, false) {
            Ok(watch) => state.watch = Some(watch),
            Err(err) => write(LogLevel::Info, &format!("hc-mic-spam-guard: no level watch: {}", err.name())),
         }
      }
   });
}

/// Keeps the volumes to put back on disk while any are changed.
fn save_held() {
   STATE.with_borrow_mut(|state| {
      let held = state.guard.held();
      if held == state.saved {
         return;
      }
      if held.is_empty() {
         storage::delete(HELD);
      } else if storage::set(HELD, &logic::encode(&held)).is_err() {
         write(LogLevel::Warn, "hc-mic-spam-guard: could not keep the volumes to put back");
         return;
      }
      state.saved = held;
   });
}

async fn set_volume(user: u64, percent: u32) {
   if let Err(err) = set_local_volume(user, percent).await {
      write(LogLevel::Info, &format!("hc-mic-spam-guard: volume not set: {}", err.name()));
   }
}

fn tell(options: &Options, name: &str, note: &Note) {
   let verbose = options.detail == Detail::Verbose;
   if options.notify && (verbose || !note.detailed()) {
      notify("MicSpamGuard", Some(&note.text(name, verbose, options.auto_unmute.ms())), false);
   }
}

/// Ends `user`'s mute and balancing without a word.
async fn release(user: u64) {
   let volume =
      STATE.with_borrow_mut(|state| state.guard.unmute(user).or_else(|| state.guard.restore(user, false)));
   if let Some(volume) = volume {
      set_volume(user, volume).await;
   }
}

/// Puts back everyone's volume and forgets the call.
async fn release_all() {
   let held = STATE.with_borrow_mut(|state| {
      state.people.clear();
      state.guard.keep(&[])
   });
   for (user, volume) in held {
      set_volume(user, volume).await;
   }
   save_held();
}

async fn unmute_all(options: &Options, by_hand: bool) {
   for user in STATE.with_borrow(|state| state.guard.muted()) {
      if let Some(volume) = STATE.with_borrow_mut(|state| state.guard.unmute(user)) {
         set_volume(user, volume).await;
         if by_hand {
            tell(options, &who(user).await.name, &Note::Unmuted);
         }
      }
   }
}

async fn restore_all(options: &Options, by_hand: bool) {
   for user in STATE.with_borrow(|state| state.guard.balanced()) {
      if let Some(percent) = STATE.with_borrow_mut(|state| state.guard.restore(user, by_hand)) {
         set_volume(user, percent).await;
         if by_hand {
            tell(options, &who(user).await.name, &Note::Restored { percent, by_hand });
         }
      }
   }
}

/// One look at everyone in the call.
async fn look(levels: Vec<Level>) {
   let options = Options::load();
   if !options.enabled || levels.is_empty() {
      release_all().await;
      return;
   }
   let config = config(&options);
   let at = now();
   let here: Vec<u64> =
      levels.iter().filter(|level| !level.mine && !level.from_stream).map(|level| level.user).collect();
   let left = STATE.with_borrow_mut(|state| {
      state.people.retain(|user, _| here.contains(user));
      state.guard.keep(&here)
   });
   for (user, volume) in left {
      set_volume(user, volume).await;
   }
   for level in levels.iter().filter(|level| !level.mine && !level.from_stream) {
      let user = level.user;
      let db = f64::from(level.db);
      let who = who(user).await;
      let (fresh, busy, ignored) = STATE.with_borrow_mut(|state| {
         let taken = at.saturating_sub(u64::from(level.age_ms));
         let fresh = state.guard.hear(user, db, taken, at).then_some(db);
         (fresh, state.guard.busy(user, db, &config), state.ignored.contains(&user))
      });
      if !busy {
         if fresh.is_some() {
            STATE.with_borrow_mut(|state| state.guard.calm(user));
         }
         continue;
      }
      if ignored
         || who.bot
         || (options.ignore_friends && who.friend)
         || local_mute(user).await.unwrap_or(false)
      {
         release(user).await;
         continue;
      }
      let Ok(volume) = local_volume(user).await else {
         continue;
      };
      let step = STATE.with_borrow_mut(|state| state.guard.step(user, fresh, volume, at, &config));
      if let Some(percent) = step.volume {
         set_volume(user, percent).await;
      }
      if let Some(note) = step.note {
         tell(&options, &who.name, &note);
      }
   }
   save_held();
}

fn text(value: impl Into<String>, style: TextStyle) -> Component {
   Component::Text(Text { value: value.into(), style, color: None })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false })
}

const fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn progress(level: u32) -> Progress {
   #[expect(clippy::cast_precision_loss, reason = "at most 100")]
   let value = level as f32 / 100.0;
   Progress { value, label: format!("{level}%") }
}

fn line(standing: &Standing, name: &str) -> String {
   let mut line = format!("{name}: {}%", standing.level);
   if standing.muted {
      line.push_str(", muted by the guard");
   } else if let Some(percent) = standing.turned {
      line.push_str(&format!(", volume {percent}%"));
   }
   line
}

/// Whether two looks need the same buttons.
fn same(a: &[Standing], b: &[Standing]) -> bool {
   a.len() == b.len()
      && a.iter().zip(b).all(|(a, b)| {
         a.user == b.user && a.muted == b.muted && a.turned.is_some() == b.turned.is_some() && a.paused == b.paused
      })
}

fn name(state: &State, user: u64) -> String {
   state.people.get(&user).map_or_else(|| format!("User {user}"), |who| who.name.clone())
}

/// Draws the window's contents. Returns the body, the rows and who each row acts on.
fn draw(state: &State, standings: &[Standing], on: bool) -> Result<(Node, Vec<Row>, Vec<u64>), UiError> {
   let body = Node::create(WINDOW, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let add = |parent: &Node, tag: u32, component: &Component| -> Result<Node, UiError> {
      let node = Node::create(tag, component)?;
      parent.insert(&node, None);
      Ok(node)
   };
   let top = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
   add(&top, TOGGLE, &button(if on { "Turn off" } else { "Turn on" }, ButtonStyle::Primary))?;
   add(&top, SETTINGS, &button("Settings", ButtonStyle::Secondary))?;
   add(&body, WINDOW, &text("Live levels", TextStyle::Heading))?;
   add(
      &body,
      WINDOW,
      &text(
         "Voice volumes balance automatically while Dynamic user volume is on. Restore pauses it for that person until \
          Resume.",
         TextStyle::Muted,
      ),
   )?;
   let mut rows = Vec::new();
   let mut users = Vec::new();
   if standings.is_empty() {
      let empty = if on { "Join a voice channel to see levels." } else { "MicSpamGuard is off." };
      add(&body, WINDOW, &text(empty, TextStyle::Muted))?;
   }
   for standing in standings {
      let at = ROWS + u32::try_from(users.len()).unwrap_or_default() * 4;
      users.push(standing.user);
      let person = add(&body, WINDOW, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
      let level = add(&person, WINDOW, &text(line(standing, &name(state, standing.user)), TextStyle::Body))?;
      // An older loader has no bar: the percent in the line above still tells the level.
      let bar = Node::create_progress(WINDOW, &progress(standing.level)).ok();
      if let Some(bar) = &bar {
         person.insert(bar, None);
      }
      let actions = add(&person, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let ignored = state.ignored.contains(&standing.user);
      add(&actions, at, &button(if ignored { "Allow" } else { "Ignore" }, ButtonStyle::Secondary))?;
      for (shown, step, label) in
         [(standing.muted, 1, "Unmute"), (standing.turned.is_some(), 2, "Restore"), (standing.paused, 3, "Resume")]
      {
         if shown {
            add(&actions, at + step, &button(label, ButtonStyle::Primary))?;
         }
      }
      rows.push(Row { level, bar });
   }
   let all = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
   if standings.iter().any(|standing| standing.turned.is_some()) {
      add(&all, RESTORE_ALL, &button("Restore all", ButtonStyle::Secondary))?;
   }
   if standings.iter().any(|standing| standing.muted) {
      add(&all, UNMUTE_ALL, &button("Unmute all", ButtonStyle::Secondary))?;
   }
   let away: Vec<u64> = state.ignored.iter().copied().filter(|user| !users.contains(user)).collect();
   if !away.is_empty() {
      add(&body, WINDOW, &text("Never muted", TextStyle::Heading))?;
      for user in away {
         let at = ROWS + u32::try_from(users.len()).unwrap_or_default() * 4;
         users.push(user);
         let row = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
         add(&row, WINDOW, &text(name(state, user), TextStyle::Body))?;
         add(&row, at, &button("Allow again", ButtonStyle::Secondary))?;
      }
   }
   Ok((body, rows, users))
}

fn open(on: bool) -> Result<(), UiError> {
   STATE.with_borrow_mut(|state| {
      let standings = state.guard.standings();
      let root = Node::create(WINDOW, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
      let (body, rows, users) = draw(state, &standings, on)?;
      root.insert(&body, None);
      let dialog = open_dialog(
         &Dialog { title: "MicSpamGuard".to_owned(), subtitle: None, size: DialogSize::Medium },
         &root,
         None,
      )?;
      state.rows = users;
      state.window =
         Some(Window { _dialog: dialog, root, body, rows, shown: standings, ignored: state.ignored.clone(), on });
      Ok(())
   })
}

/// Brings the open window up to date: levels in place, and the rows anew only when someone's
/// buttons change.
fn refresh(on: bool) {
   STATE.with_borrow_mut(|state| {
      let Some(mut window) = state.window.take() else {
         return;
      };
      let standings = state.guard.standings();
      if window.on == on && window.ignored == state.ignored && same(&window.shown, &standings) {
         for ((row, old), new) in window.rows.iter().zip(&window.shown).zip(&standings) {
            if old != new {
               let _ = row.level.update(&text(line(new, &name(state, new.user)), TextStyle::Body));
               if let Some(bar) = &row.bar {
                  let _ = bar.update_progress(&progress(new.level));
               }
            }
         }
         window.shown = standings;
      } else if let Ok((body, rows, users)) = draw(state, &standings, on) {
         window.root.remove(&window.body);
         window.root.insert(&body, None);
         window.body = body;
         window.rows = rows;
         window.shown = standings;
         window.ignored.clone_from(&state.ignored);
         window.on = on;
         state.rows = users;
      }
      state.window = Some(window);
   });
}

fn face(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Mic Spam Guard" } else { "Mic Spam Guard (off)" }.to_owned(),
      icon:     Some(Icon::Svg(ICON.to_owned())),
      style:    ButtonStyle::Icon,
      active:   !on,
      disabled: false,
   })
}

fn place_button(on: bool) {
   STATE.with_borrow_mut(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&face(on));
         return;
      }
      let placed =
         Node::create(OPEN, &face(on)).and_then(|node| Ok((mount(Slot::AccountActions.name(), &node)?, node)));
      match placed {
         Ok((mounted, node)) => state.button = Some((node, mounted)),
         Err(err) => write(LogLevel::Info, &format!("hc-mic-spam-guard: no account row button: {}", err.name())),
      }
   });
}

fn toggle_ignored(user: u64) {
   STATE.with_borrow_mut(|state| {
      if let Some(at) = state.ignored.iter().position(|other| *other == user) {
         state.ignored.remove(at);
      } else {
         state.ignored.push(user);
      }
      if storage::set(IGNORED, &logic::encode_ids(&state.ignored)).is_err() {
         toast("MicSpamGuard: could not save the ignore list");
      }
   });
}

async fn row_pressed(tag: u32, options: &Options) {
   let at = ((tag - ROWS) / 4) as usize;
   let Some(user) = STATE.with_borrow(|state| state.rows.get(at).copied()) else {
      return;
   };
   match RowAction::of(tag - ROWS) {
      RowAction::Ignore => {
         toggle_ignored(user);
         if STATE.with_borrow(|state| state.ignored.contains(&user)) {
            release(user).await;
         }
      },
      RowAction::Unmute => {
         if let Some(volume) = STATE.with_borrow_mut(|state| state.guard.unmute(user)) {
            set_volume(user, volume).await;
            tell(options, &who(user).await.name, &Note::Unmuted);
         }
      },
      RowAction::Restore => {
         if let Some(percent) = STATE.with_borrow_mut(|state| state.guard.restore(user, true)) {
            set_volume(user, percent).await;
            tell(options, &who(user).await.name, &Note::Restored { percent, by_hand: true });
         }
      },
      RowAction::Resume => STATE.with_borrow_mut(|state| state.guard.resume(user)),
   }
   save_held();
}

struct MicSpamGuard;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [voice, gateway],
   description: "Smoothly balances voice volumes and protects the call from sustained extreme loudness",
   version: "0.1.0",
   author: "Kurtzon and DavidHiFi (from TestCord's MicSpamGuard)",
   enabled: false,
)]
impl Plugin for MicSpamGuard {
   async fn init() -> Result<(), String> {
      let ignored = storage::get(IGNORED).map(|text| logic::decode_ids(&text)).unwrap_or_default();
      STATE.with_borrow_mut(|state| state.ignored = ignored);
      // Volumes a restart left changed. Kept for the next start when the voice engine is not
      // up yet.
      let left = storage::get(HELD).map(|text| logic::decode(&text)).unwrap_or_default();
      if !left.is_empty() {
         let mut failed = Vec::new();
         for (user, volume) in left {
            if set_local_volume(user, volume).await.is_err() {
               failed.push((user, volume));
            }
         }
         if failed.is_empty() {
            storage::delete(HELD);
         } else {
            let _ = storage::set(HELD, &logic::encode(&failed));
         }
      }
      let options = Options::load();
      place_button(options.enabled);
      sync_watch(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Enabled => {
            sync_watch(&options);
            if !options.enabled {
               release_all().await;
            }
            place_button(options.enabled);
         },
         OptionsKey::AutoMute if !options.auto_mute => unmute_all(&options, false).await,
         OptionsKey::Dynamic => {
            STATE.with_borrow_mut(|state| state.guard.resume_all());
            if !options.dynamic {
               restore_all(&options, false).await;
            }
         },
         _ => {},
      }
      save_held();
      refresh(options.enabled);
   }

   async fn voice_levels(_tag: u32, levels: Vec<Level>) {
      if BUSY.replace(true) {
         return;
      }
      look(levels).await;
      BUSY.set(false);
      refresh(Options::load().enabled);
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if matches!(event, UiEvent::Dismissed) {
         STATE.with_borrow_mut(|state| state.window = None);
         return;
      }
      if !matches!(event, UiEvent::Press) {
         return;
      }
      let options = Options::load();
      match tag {
         OPEN => {
            if let Err(err) = open(options.enabled) {
               toast(&format!("MicSpamGuard: the window did not open ({})", err.name()));
            }
            return;
         },
         TOGGLE => {
            if settings::set("enabled", &SettingValue::Switch(!options.enabled)) {
               toast(if options.enabled { "MicSpamGuard disabled." } else { "MicSpamGuard enabled." });
            }
            return;
         },
         SETTINGS => {
            STATE.with_borrow_mut(|state| state.window = None);
            if open_sunbird_settings(Some("hc-mic-spam-guard")).is_err() {
               toast("MicSpamGuard: the settings did not open");
            }
            return;
         },
         RESTORE_ALL => restore_all(&options, true).await,
         UNMUTE_ALL => unmute_all(&options, true).await,
         tag if tag >= ROWS => row_pressed(tag, &options).await,
         _ => return,
      }
      save_held();
      refresh(options.enabled);
   }
}
