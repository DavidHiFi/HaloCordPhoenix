//! StereoGuard from TestCord: silences anyone in your call whose audio is not centred mono, until
//! it has been mono or quiet for a while. Only what you hear changes.
//!
//! The scores come from the native library Force Mono also uses (`../hc-force-mono/native`), which
//! reads each person's sound as Discord decodes it. It only listens while you are in a call. The
//! button by your name opens the original's live scores. Every volume it changes is kept on disk
//! until it is put back, so a restart mid-call leaves nobody silenced.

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
   Fade,
   Guard,
   Standing,
};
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
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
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
      open_dialog,
      open_sunbird_settings,
      toast,
   },
   voice::{
      local_mute,
      local_volume,
      participants,
      set_local_volume,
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

   const fn label(self) -> &'static str {
      match self {
         Self::Off => "a while",
         Self::Three => "3 seconds",
         Self::Five => "5 seconds",
         Self::Ten => "10 seconds",
         Self::Thirty => "30 seconds",
         Self::Minute => "1 minute",
         Self::TwoMinutes => "2 minutes",
         Self::FiveMinutes => "5 minutes",
      }
   }
}

#[derive(Clone, sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Enabled",
      description = "Watch the call and silence anyone whose audio is not fully mono: slight panning, stereo width, panning around, or reverb tails.",
      default = true
   )]
   enabled:        bool,
   #[setting(
      key = "threshold",
      title = "Threshold",
      description = "From -40 to -4. Silence when the stereo content passes this level, in dB relative to the center. -40 catches even a hint of panning or reverb; -4 only heavy stereo. Lower means stricter. Check the live scores above.",
      default = -22.0
   )]
   threshold:      f64,
   #[setting(
      key = "sensitivity",
      title = "Sensitivity",
      description = "From 1 to 10. How much non-mono audio is needed before the guard acts. Higher reacts to shorter and quieter bits.",
      default = 7.0
   )]
   sensitivity:    f64,
   #[setting(
      key = "autoUnmute",
      title = "Auto unmute",
      description = "How long they have to STAY mono or quiet before their volume returns smoothly. Stereo again restarts the wait. Off keeps them silenced until you restore them.",
      default = Unmute::Ten
   )]
   auto_unmute:    Unmute,
   #[setting(key = "ignoreFriends", title = "Ignore friends", description = "Never mute your friends.", default = true)]
   ignore_friends: bool,
   #[setting(
      key = "notify",
      title = "Notify",
      description = "Show a toast when the guard mutes, unmutes, or auto-unmutes someone.",
      default = true
   )]
   notify:         bool,
}

impl Options {
   fn config(&self) -> Config {
      Config {
         threshold: logic::threshold(self.threshold),
         needed:    logic::needed(self.sensitivity),
         unmute_ms: self.auto_unmute.ms(),
      }
   }
}

/// The SHA-256 of the library Force Mono builds.
const SHA256: &str = include_str!("../../hc-force-mono/native.sha256");
/// Never fetched: Sunbird uses the copy saved as `native/<sha256>.dll` in its home when its hash
/// matches. The host is not a valid name, so without that copy the load fails.
const URL: &str = "https://[hc-force-mono]/hc_force_mono_native.dll";

const LOOP: u32 = 0;
const OPEN: u32 = 1;
const WINDOW: u32 = 2;
const TOGGLE: u32 = 3;
const SETTINGS: u32 = 4;
const UNMUTE_ALL: u32 = 5;
const VOICE: u32 = 6;
/// Row buttons: this plus two for each person in the window: ignore, then unmute.
const ROWS: u32 = 1000;

/// How often the call's people are read again.
const SCAN_MS: u64 = 500;
/// How often the open window is brought up to date.
const REFRESH_MS: u64 = 250;

const IGNORED: &str = "ignored";
const HELD: &str = "held";

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><rect x="4.4" y="7" width="2.4" height="10" rx="1.2" fill="currentColor"/><rect x="17.2" y="7" width="2.4" height="10" rx="1.2" fill="currentColor"/><path d="M9.6 12h4.8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M11 10.1 9.1 12l1.9 1.9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/><path d="M13 10.1 14.9 12 13 13.9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

#[derive(Clone)]
struct Who {
   name:   String,
   bot:    bool,
   friend: bool,
}

/// One person's row: their score text and bar, updated in place.
struct Row {
   level: Node,
   bar:   Option<Node>,
}

struct Window {
   _dialog: Mounted,
   root:    Node,
   body:    Node,
   rows:    Vec<Row>,
   /// What the rows were built from, scores aside, so a new score never rebuilds them.
   shown:   Vec<Standing>,
   ignored: Vec<u64>,
   on:      bool,
}

#[derive(Default)]
struct State {
   guard:   Guard,
   people:  HashMap<u64, Who>,
   ignored: Vec<u64>,
   saved:   Vec<(u64, u32)>,
   window:  Option<Window>,
   button:  Option<(Node, Mounted)>,
   hook:    Option<Subscription>,
   /// Who each row button in the window acts on.
   rows:    Vec<u64>,
   /// The streams that are someone's voice. A screen share's sound is stereo on purpose.
   voices:  Vec<(u64, u32)>,
   /// When to ask that again.
   asking:  logic::Asking,
   scanned: u64,
   drawn:   u64,
   /// The library's clock at the last look.
   since:   u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static LIBRARY: Flag<Option<u32>> = const { Flag::new(None) };
   /// Goes up with each start, so only the newest loop keeps looking.
   static RUN: Flag<u64> = const { Flag::new(0) };
   static LOOKING: Flag<bool> = const { Flag::new(false) };
   /// The settings, read once and then kept up to date by `setting_changed`, so the looks
   /// several times a second never read them again.
   static OPTIONS: RefCell<Option<Options>> = const { RefCell::new(None) };
}

fn options() -> Options {
   OPTIONS.with_borrow_mut(|options| options.get_or_insert_with(Options::load).clone())
}

async fn first(query: &str, key: String) -> Option<Vec<Cell>> {
   sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()
}

/// Reads who `user` is from the cache, once for each call.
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
         write(Level::Warn, "hc-stereo-guard: could not keep the volumes to put back");
         return;
      }
      state.saved = held;
   });
}

async fn set_volume(user: u64, percent: u32) -> bool {
   match set_local_volume(user, percent).await {
      Ok(()) => true,
      Err(err) => {
         write(Level::Info, &format!("hc-stereo-guard: volume not set: {}", err.name()));
         false
      },
   }
}

/// Puts someone's volume back. Gives back whether they were silenced.
async fn release(user: u64) -> bool {
   let Some(volume) = STATE.with_borrow_mut(|state| state.guard.release(user, state.since)) else {
      return false;
   };
   set_volume(user, volume).await;
   true
}

async fn unmute(user: u64, options: &Options) {
   if release(user).await && options.notify {
      toast(&format!("StereoGuard unmuted {}.", who(user).await.name));
   }
}

/// Puts back everyone's volume and forgets the call.
async fn release_all() {
   let held = STATE.with_borrow_mut(|state| {
      state.people.clear();
      state.voices.clear();
      state.asking = logic::Asking::default();
      state.guard.keep(&[], state.since)
   });
   for (user, volume) in held {
      set_volume(user, volume).await;
   }
   save_held();
}

/// Which streams are people's voices, from the voice connection's own stats.
async fn voices() -> Option<Vec<(u64, u32)>> {
   let reply = command("voice_media_stats".to_owned(), "{}".to_owned()).await.ok()?;
   let json = Value::parse(&reply)?;
   let mut voices = Vec::new();
   for connection in json.get("connections")?.items() {
      // Streams have connections of their own.
      if connection.get("context").and_then(|context| context.text()).as_deref() != Some("voice") {
         continue;
      }
      for section in connection.get("sections").map(|list| list.items()).unwrap_or_default() {
         if section.get("id").and_then(|id| id.text()).as_deref() != Some("audio_recv") {
            continue;
         }
         let groups = section.get("groups").map(|list| list.items()).unwrap_or_default();
         voices.extend(groups.iter().filter_map(|group| logic::subtitle_source(&group.get("subtitle")?.text()?)));
      }
   }
   Some(voices)
}

/// Reads who is in the call again when it is time. `false` outside a call.
async fn scan() -> bool {
   let at = now();
   if at.saturating_sub(STATE.with_borrow(|state| state.scanned)) < SCAN_MS {
      return true;
   }
   let Ok(people) = participants(None).await else {
      return false;
   };
   let me = current_user();
   let here: Vec<u64> = people.iter().map(|person| person.user).filter(|user| Some(*user) != me).collect();
   let left = STATE.with_borrow_mut(|state| {
      state.scanned = at;
      state.people.retain(|user, _| here.contains(user));
      state.guard.keep(&here, state.since)
   });
   for (user, volume) in left {
      set_volume(user, volume).await;
   }
   for user in here {
      who(user).await;
   }
   // Someone ignored or muted by hand meanwhile keeps the volume they had.
   for (user, _) in STATE.with_borrow(|state| state.guard.held()) {
      let ignored = STATE.with_borrow(|state| state.ignored.contains(&user));
      if ignored || local_mute(user).await.unwrap_or(false) {
         release(user).await;
      }
   }
   true
}

/// Whether `heard` is someone's voice, not their screen share.
fn is_voice(voices: &[(u64, u32)], heard: &logic::Heard) -> bool {
   voices.iter().any(|(user, ssrc)| *user == heard.user && heard.ids.contains(ssrc))
}

/// One look at everyone in the call. Gives back how long until the next, or `None` outside one.
async fn look(library: u32, options: &Options) -> Result<Option<u32>, String> {
   if !scan().await {
      return Ok(None);
   }
   let config = options.config();
   let since = STATE.with_borrow(|state| state.since);
   let reply = call(library, "hc_voice_levels", since.to_string().as_bytes())?.unwrap_or_default();
   let report = logic::parse(&String::from_utf8_lossy(&reply)).ok_or("the library's answer makes no sense")?;
   STATE.with_borrow_mut(|state| state.since = report.now);
   if !report.on {
      return Ok(Some(1000));
   }
   let at = now();
   let unknown = STATE.with_borrow(|state| logic::unknown(&state.voices, &report.heard));
   if STATE.with_borrow(|state| state.asking.due(&unknown, at)) {
      let found = voices().await;
      STATE.with_borrow_mut(|state| {
         state.asking.asked(unknown, at);
         state.voices = found.unwrap_or_default();
      });
   }
   let mut hits = Vec::new();
   STATE.with_borrow_mut(|state| {
      for heard in report.heard.iter().filter(|heard| is_voice(&state.voices, heard)) {
         let exempt = state.ignored.contains(&heard.user)
            || state.people.get(&heard.user).is_none_or(|who| who.bot || (options.ignore_friends && who.friend));
         if let Some(db) = state.guard.hear(heard.user, &heard.readings, &config, exempt) {
            hits.push((heard.user, db));
         }
      }
      state.guard.pass(report.now);
   });
   for (user, db) in hits {
      silence(user, db, report.now, options).await;
   }
   for (user, _) in STATE.with_borrow(|state| state.guard.held()) {
      let Ok(current) = local_volume(user).await else {
         continue;
      };
      match STATE.with_borrow_mut(|state| state.guard.fade(user, current, report.now, &config)) {
         Fade::Volume(percent) => {
            set_volume(user, percent).await;
         },
         Fade::Done(percent) => {
            set_volume(user, percent).await;
            if options.notify {
               let name = who(user).await.name;
               toast(&format!("StereoGuard auto-unmuted {name} after {}.", options.auto_unmute.label()));
            }
         },
         Fade::Stay | Fade::Lost => {},
      }
   }
   save_held();
   if STATE.with_borrow(|state| state.window.is_some() && at.saturating_sub(state.drawn) >= REFRESH_MS) {
      refresh(options);
   }
   let rest = STATE.with_borrow(|state| {
      let rest = state.guard.rest(report.now, &config);
      if state.window.is_some() { rest.min(250) } else { rest }
   });
   Ok(Some(rest))
}

/// Turns someone's volume to nothing, unless they are muted already.
async fn silence(user: u64, db: f64, at: u64, options: &Options) {
   if local_mute(user).await.unwrap_or(true) {
      return;
   }
   let Ok(volume) = local_volume(user).await else {
      return;
   };
   if !STATE.with_borrow_mut(|state| state.guard.hold(user, volume, at)) {
      return;
   }
   // On disk before it changes, so a crash in between cannot lose it.
   save_held();
   if !set_volume(user, 0).await {
      STATE.with_borrow_mut(|state| state.guard.release(user, at));
      save_held();
      return;
   }
   if options.notify {
      toast(&format!("StereoGuard muted {} for obnoxious stereo ({db:.0} dB).", who(user).await.name));
   }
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

fn progress(db: i32) -> Progress {
   #[expect(clippy::cast_precision_loss, reason = "between -40 and 0")]
   let value = (db + 40) as f32 / 40.0;
   Progress { value, label: format!("{db} dB") }
}

/// Someone's name and score, red once it is over the threshold.
fn line(standing: &Standing, name: &str) -> Component {
   let muted = if standing.muted { ", muted by the guard" } else { "" };
   Component::Text(Text {
      value: format!("{name}: {} dB{muted}", standing.db),
      style: TextStyle::Body,
      color: standing.over.then_some(0xF3_8B_A8),
   })
}

/// Whether two looks need the same buttons.
fn same(a: &[Standing], b: &[Standing]) -> bool {
   a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.user == b.user && a.muted == b.muted)
}

fn name(state: &State, user: u64) -> String {
   state.people.get(&user).map_or_else(|| format!("User {user}"), |who| who.name.clone())
}

/// Draws the window's contents. Returns the body, the rows and who each row acts on.
fn draw(state: &State, standings: &[Standing], options: &Options) -> Result<(Node, Vec<Row>, Vec<u64>), UiError> {
   let body = Node::create(WINDOW, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let add = |parent: &Node, tag: u32, component: &Component| -> Result<Node, UiError> {
      let node = Node::create(tag, component)?;
      parent.insert(&node, None);
      Ok(node)
   };
   let top = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
   add(&top, TOGGLE, &button(if options.enabled { "Turn off" } else { "Turn on" }, ButtonStyle::Primary))?;
   add(&top, SETTINGS, &button("Settings", ButtonStyle::Secondary))?;
   add(&body, WINDOW, &text("Live stereo scores", TextStyle::Heading))?;
   add(
      &body,
      WINDOW,
      &text(
         format!(
            "Anything not centered mono shows up here in dB: slight panning, stereo width, panning around, and reverb \
             all push the score up. -40 dB is the faintest stereo, 0 dB is full width. Your threshold is {:.0} dB.",
            options.config().threshold
         ),
         TextStyle::Muted,
      ),
   )?;
   let mut rows = Vec::new();
   let mut users = Vec::new();
   let add_row = |users: &mut Vec<u64>, user: u64| {
      users.push(user);
      ROWS + u32::try_from(users.len() - 1).unwrap_or_default() * 2
   };
   if standings.is_empty() {
      let empty = if options.enabled { "Join a voice channel to see scores." } else { "StereoGuard is off." };
      add(&body, WINDOW, &text(empty, TextStyle::Muted))?;
   }
   for standing in standings {
      let at = add_row(&mut users, standing.user);
      let person = add(&body, WINDOW, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
      let level = add(&person, WINDOW, &line(standing, &name(state, standing.user)))?;
      // An older loader has no bar: the line above still tells the score.
      let bar = Node::create_progress(WINDOW, &progress(standing.db)).ok();
      if let Some(bar) = &bar {
         person.insert(bar, None);
      }
      let actions = add(&person, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let ignored = state.ignored.contains(&standing.user);
      add(&actions, at, &button(if ignored { "Allow" } else { "Ignore" }, ButtonStyle::Secondary))?;
      if standing.muted {
         add(&actions, at + 1, &button("Unmute", ButtonStyle::Primary))?;
      }
      rows.push(Row { level, bar });
   }
   add(&body, WINDOW, &text("Source: Discord Desktop native participant audio", TextStyle::Muted))?;
   let muted: Vec<u64> = standings.iter().filter(|standing| standing.muted).map(|standing| standing.user).collect();
   if !muted.is_empty() {
      add(&body, WINDOW, &text("Muted by the guard", TextStyle::Heading))?;
      for user in muted {
         let at = add_row(&mut users, user);
         let row = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
         add(&row, WINDOW, &text(name(state, user), TextStyle::Body))?;
         add(&row, at + 1, &button("Unmute", ButtonStyle::Secondary))?;
      }
      add(&body, UNMUTE_ALL, &button("Unmute all", ButtonStyle::Secondary))?;
   }
   if !state.ignored.is_empty() {
      add(&body, WINDOW, &text("Never muted", TextStyle::Heading))?;
      for user in state.ignored.iter().copied() {
         let at = add_row(&mut users, user);
         let row = add(&body, WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
         add(&row, WINDOW, &text(name(state, user), TextStyle::Body))?;
         add(&row, at, &button("Allow again", ButtonStyle::Secondary))?;
      }
   }
   Ok((body, rows, users))
}

fn open(options: &Options) -> Result<(), UiError> {
   STATE.with_borrow_mut(|state| {
      let standings = state.guard.standings(&options.config());
      let root = Node::create(WINDOW, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
      let (body, rows, users) = draw(state, &standings, options)?;
      root.insert(&body, None);
      let dialog = open_dialog(
         &Dialog { title: "StereoGuard".to_owned(), subtitle: None, size: DialogSize::Medium },
         &root,
         None,
      )?;
      state.rows = users;
      state.window = Some(Window {
         _dialog: dialog,
         root,
         body,
         rows,
         shown: standings,
         ignored: state.ignored.clone(),
         on: options.enabled,
      });
      Ok(())
   })
}

/// Brings the open window up to date: scores in place, and the rows anew only when someone's
/// buttons change.
fn refresh(options: &Options) {
   STATE.with_borrow_mut(|state| {
      let Some(mut window) = state.window.take() else {
         return;
      };
      state.drawn = now();
      let standings = state.guard.standings(&options.config());
      if window.on == options.enabled && window.ignored == state.ignored && same(&window.shown, &standings) {
         for ((row, old), new) in window.rows.iter().zip(&window.shown).zip(&standings) {
            if old != new {
               let _ = row.level.update(&line(new, &name(state, new.user)));
               if let Some(bar) = &row.bar {
                  let _ = bar.update_progress(&progress(new.db));
               }
            }
         }
         window.shown = standings;
      } else if let Ok((body, rows, users)) = draw(state, &standings, options) {
         window.root.remove(&window.body);
         window.root.insert(&body, None);
         window.body = body;
         window.rows = rows;
         window.shown = standings;
         window.ignored.clone_from(&state.ignored);
         window.on = options.enabled;
         state.rows = users;
      }
      state.window = Some(window);
   });
}

fn face(on: bool) -> Component {
   Component::Button(Button {
      label:    "Stereo Guard".to_owned(),
      icon:     Some(Icon::Svg(ICON.to_owned())),
      style:    if on { ButtonStyle::Icon } else { ButtonStyle::Danger },
      active:   false,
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
         Err(err) => write(Level::Info, &format!("hc-stereo-guard: no account row button: {}", err.name())),
      }
   });
}

async fn toggle_ignored(user: u64) {
   let added = STATE.with_borrow_mut(|state| {
      let at = state.ignored.iter().position(|other| *other == user);
      match at {
         Some(at) => {
            state.ignored.remove(at);
         },
         None => state.ignored.push(user),
      }
      if storage::set(IGNORED, &logic::encode_ids(&state.ignored)).is_err() {
         toast("StereoGuard: could not save the ignore list");
      }
      at.is_none()
   });
   if added {
      release(user).await;
   }
}

/// Starts looking, unless it is off.
fn start(options: &Options) {
   let run = RUN.get() + 1;
   RUN.set(run);
   if options.enabled {
      defer(LOOP, run);
   }
}

async fn library() -> Result<u32, String> {
   if let Some(library) = LIBRARY.get() {
      return Ok(library);
   }
   let library = load(URL.to_owned(), SHA256.trim().to_owned()).await?;
   LIBRARY.set(Some(library));
   Ok(library)
}

struct StereoGuard;

#[sunbird_sdk::plugin(
   platform: "windows",
   settings: Options,
   grants: [native, voice, gateway, discord_write],
   description: "Locally silences anyone whose audio is not fully mono: slight panning, stereo width, panning around, or reverb tails. Centered mono voice is never touched.",
   version: "0.1.0",
   author: "Kurtzon and DavidHiFi (from TestCord's StereoGuard)",
   enabled: false,
)]
impl Plugin for StereoGuard {
   async fn init() -> Result<(), String> {
      let ignored = storage::get(IGNORED).map(|text| logic::decode_ids(&text)).unwrap_or_default();
      STATE.with_borrow_mut(|state| state.ignored = ignored);
      // Volumes a restart left at nothing. Kept for the next start when the voice engine is not
      // up yet.
      let left = storage::get(HELD).map(|text| logic::decode(&text)).unwrap_or_default();
      if !left.is_empty() {
         let mut failed = Vec::new();
         for (user, volume) in left {
            if !set_volume(user, volume).await {
               failed.push((user, volume));
            }
         }
         if failed.is_empty() {
            storage::delete(HELD);
         } else {
            let _ = storage::set(HELD, &logic::encode(&failed));
         }
      }
      let hook = subscribe(VOICE, "VOICE_STATE_UPDATE", Filter { channel: None, guild: None, author: None })
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.hook = Some(hook));
      let options = Options::load();
      place_button(options.enabled);
      start(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      OPTIONS.with_borrow_mut(|kept| *kept = Some(options.clone()));
      if key == OptionsKey::Enabled {
         place_button(options.enabled);
         start(&options);
         if !options.enabled {
            release_all().await;
         }
      }
      refresh(&options);
   }

   /// Joining voice starts the looks; they stop by themselves once out of voice.
   async fn gateway_event(_tag: u32, payload: &Payload) {
      if LOOKING.get() {
         return;
      }
      let json = payload.json();
      let mine = json.get("user_id").and_then(|user| user.unsigned()) == current_user();
      if mine && json.get("channel_id").and_then(|channel| channel.unsigned()).is_some() {
         start(&Options::load());
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      let library = match library().await {
         Ok(library) => library,
         Err(err) => {
            write(Level::Warn, &format!("hc-stereo-guard: native library not loaded: {err}"));
            return;
         },
      };
      LOOKING.set(true);
      // The voice engine connects a few seconds after the account shows up in the channel.
      let mut misses = 0;
      while RUN.get() == run && misses < 20 {
         let rest = match look(library, &options()).await {
            Ok(Some(rest)) => {
               misses = 0;
               rest
            },
            Ok(None) => {
               if misses == 0 {
                  release_all().await;
                  refresh(&options());
               }
               misses += 1;
               500
            },
            Err(err) => {
               write(Level::Warn, &format!("hc-stereo-guard: {err}"));
               misses += 1;
               1000
            },
         };
         sleep(rest).await;
      }
      // A newer loop is looking already unless this one is the newest.
      if RUN.get() == run || !options().enabled {
         LOOKING.set(false);
         let _ = call(library, "hc_voice_levels", b"");
         release_all().await;
      }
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
            // Names for the list of people never muted who are not in the call.
            for user in STATE.with_borrow(|state| state.ignored.clone()) {
               who(user).await;
            }
            if let Err(err) = open(&options) {
               toast(&format!("StereoGuard: the window did not open ({})", err.name()));
            }
            return;
         },
         TOGGLE => {
            if settings::set("enabled", &SettingValue::Switch(!options.enabled)) {
               toast(if options.enabled { "Stereo Guard disabled." } else { "Stereo Guard enabled." });
            }
            return;
         },
         SETTINGS => {
            STATE.with_borrow_mut(|state| state.window = None);
            if open_sunbird_settings(Some("hc-stereo-guard")).is_err() {
               toast("StereoGuard: the settings did not open");
            }
            return;
         },
         UNMUTE_ALL => {
            for (user, _) in STATE.with_borrow(|state| state.guard.held()) {
               unmute(user, &options).await;
            }
         },
         tag if tag >= ROWS => {
            let at = ((tag - ROWS) / 2) as usize;
            let Some(user) = STATE.with_borrow(|state| state.rows.get(at).copied()) else {
               return;
            };
            if (tag - ROWS) % 2 == 0 {
               toggle_ignored(user).await;
            } else {
               unmute(user, &options).await;
            }
         },
         _ => return,
      }
      save_held();
      refresh(&options);
   }
}
