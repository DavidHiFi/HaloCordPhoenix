//! Do Not Disturb While Gaming (Vencord's AutoDNDWhilePlaying idea): when Discord shows you
//! playing a game, your status goes to the one you picked in the settings (Do Not Disturb by
//! default), and when the game ends it goes back to what you had, unless you changed it yourself
//! while playing.
mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Hold,
   Session,
   Step,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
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
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   storage,
   ui::toast,
};
use sunbird_sdk::Event;

const TICK_MS: u32 = 5_000;
/// After an account switch, how long sessions events are not taken as the new account's games.
const SWITCH_SETTLE_MS: u64 = 5_000;
/// After a failed status change, how long before trying again.
const RETRY_MS: u64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum StatusToSet {
   #[choice(value = "online", label = "Online")]
   Online,
   #[choice(value = "idle", label = "Idle")]
   Idle,
   #[choice(value = "dnd", label = "Do Not Disturb")]
   Dnd,
   #[choice(value = "invisible", label = "Invisible")]
   Invisible,
}

impl StatusToSet {
   fn status(self) -> &'static str {
      match self {
         StatusToSet::Online => "online",
         StatusToSet::Idle => "idle",
         StatusToSet::Dnd => "dnd",
         StatusToSet::Invisible => "invisible",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "statusToSet",
      title = "Status to set while playing",
      description = "The status your account goes to while a game runs, and back to yours after",
      default = StatusToSet::Dnd
   )]
   status_to_set: StatusToSet,
   #[setting(
      key = "startAfter",
      title = "Wait before the status change (seconds)",
      description = "How long a game has to run first, so a launcher or a quick check doesn't count",
      default = 15.0
   )]
   start_after: f64,
   #[setting(
      key = "endAfter",
      title = "Wait after the game (seconds)",
      description = "How long no game has to run before your status goes back, so a game restarting doesn't count",
      default = 30.0
   )]
   end_after:   f64,
   #[setting(
      key = "everywhere",
      title = "Games on your other devices count",
      description = "Off: only games Discord sees on this computer",
      default = true
   )]
   everywhere:  bool,
   #[setting(
      key = "invisibleToo",
      title = "Also when you're Invisible",
      description = "Off: Invisible stays Invisible, since the chosen status would show you",
      default = false
   )]
   invisible:   bool,
   #[setting(
      key = "ignore",
      title = "Ignore these games",
      description = "Names, comma separated, that never count (for example Custom RPC's game)",
      default = ""
   )]
   ignore:      String,
   #[setting(
      key = "notify",
      title = "Say when it changes",
      description = "A short note when your status changes for a game and back",
      default = true
   )]
   notify:      bool,
   #[setting(
      key = "dryRun",
      title = "Only log what it would do",
      description = "Changes nothing: writes each change it would make to the HaloCord console",
      default = false
   )]
   dry_run:     bool,
}

impl Options {
   fn millis(seconds: f64, low: u64, high: u64) -> u64 {
      if seconds.is_finite() {
         ((seconds * 1000.0) as u64).clamp(low, high)
      } else {
         low
      }
   }

   fn start_ms(&self) -> u64 {
      Self::millis(self.start_after, 0, 600_000)
   }

   fn end_ms(&self) -> u64 {
      Self::millis(self.end_after, 5_000, 600_000)
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Sessions,
   Tick,
}

#[derive(Default)]
struct State {
   hooks:       Vec<Subscription>,
   /// This computer's session id, from READY.
   mine:        Option<String>,
   sessions:    Vec<Session>,
   game:        Option<String>,
   game_since:  Option<u64>,
   quiet_since: Option<u64>,
   /// A start was tried for the game running now (or you chose your status while it started).
   tried:       bool,
   /// The status Discord reported when the game running now was first seen.
   start_status: Option<String>,
   /// The account the game was seen for: a switch starts over, so one account's game never
   /// changes another's status.
   seen_for:    Option<u64>,
   /// Discord has reported Do Not Disturb since the plugin set it (a hold found at start counts).
   confirmed:   bool,
   /// When the plugin started (ms): only a hold from before that can be stale.
   started:     u64,
   /// When another account came to the front: events queued before the switch may still be the
   /// other account's, so games seen this soon after don't count.
   switched_at: u64,
   /// What a dry run would hold.
   dry:         Option<Hold>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   /// No status change before this time (ms), after one failed.
   static RETRY_AT: Cell<u64> = const { Cell::new(0) };
}

fn say(level: Level, text: &str) {
   write(level, &format!("game-dnd: {text}"));
}

fn key(user: u64) -> String {
   format!("hold:{user}")
}

fn held(user: u64, dry: bool) -> Option<Hold> {
   if dry {
      return STATE.with_borrow(|state| state.dry.clone());
   }
   storage::get(&key(user)).as_deref().and_then(logic::decode)
}

/// The hold to act on and whether it is a dry run's: a real one (a Do Not Disturb the plugin
/// really set) always wins, so turning the dry run on never leaves it behind.
fn current_hold(user: u64, dry_run: bool) -> (Option<Hold>, bool) {
   match held(user, false) {
      Some(real) => (Some(real), false),
      None => (if dry_run { held(user, true) } else { None }, dry_run),
   }
}

fn keep(user: u64, hold: Option<&Hold>, dry: bool) -> bool {
   if dry {
      STATE.with_borrow_mut(|state| state.dry = hold.cloned());
      return true;
   }
   match hold {
      Some(hold) => {
         if storage::set(&key(user), &logic::encode(hold)).is_ok() {
            return true;
         }
         // Sunbird may keep the value in memory even when it reports a disk error: a hold the
         // plugin then doesn't act on must not stay, or a Do Not Disturb you pick later would be
         // taken for the plugin's and undone.
         storage::delete(&key(user));
         false
      },
      None => {
         storage::delete(&key(user));
         true
      },
   }
}

fn text(json: &Value, field: &str) -> Option<String> {
   json.get(field)?.text()
}

fn sessions_of(list: &Value) -> Vec<Session> {
   if list.kind() != Kind::Array {
      return Vec::new();
   }
   list.items()
      .iter()
      .map(|session| {
         let games = session
            .get("activities")
            .filter(|list| list.kind() == Kind::Array)
            .map(|list| {
               list.items()
                  .iter()
                  .filter(|activity| activity.get("type").and_then(|kind| kind.unsigned()) == Some(0))
                  .filter_map(|activity| text(activity, "name"))
                  .collect()
            })
            .unwrap_or_default();
         Session {
            id: text(session, "session_id").unwrap_or_default(),
            status: text(session, "status").unwrap_or_default(),
            games,
         }
      })
      .collect()
}

/// Takes a new sessions list: the game it shows, and whether you changed your status while held.
fn take(sessions: Vec<Session>) {
   let options = Options::load();
   let ignore = logic::ignore_list(&options.ignore);
   let at = now();
   let user = current_user();
   let status = STATE.with_borrow_mut(|state| {
      if state.seen_for != user {
         // Another account came to the front: what was seen belongs to the one before.
         if state.seen_for.is_some() {
            state.switched_at = at;
         }
         state.seen_for = user;
         state.game = None;
         state.game_since = None;
         state.quiet_since = None;
         state.tried = false;
         state.start_status = None;
         state.confirmed = true;
      }
      state.sessions = sessions;
      let status = logic::status_of(&state.sessions, state.mine.as_deref());
      let game = if at.saturating_sub(state.switched_at) < SWITCH_SETTLE_MS {
         // Possibly the account before's, queued before the switch.
         None
      } else {
         logic::game_of(&state.sessions, state.mine.as_deref(), options.everywhere, &ignore)
      };
      match (&game, &state.game) {
         (Some(_), None) => {
            state.game_since = Some(at);
            state.quiet_since = None;
            state.start_status.clone_from(&status);
         },
         (None, Some(_)) => {
            state.quiet_since = Some(at);
            state.game_since = None;
            state.tried = false;
         },
         (None, None) if state.quiet_since.is_none() => state.quiet_since = Some(at),
         _ => {},
      }
      if game != state.game {
         say(Level::Info, &match &game {
            Some(name) => format!("playing {name}"),
            None => "no game".to_owned(),
         });
      }
      state.game.clone_from(&game);
      status
   });
   let Some(user) = user else { return };
   let Some(status) = status else { return };
   let (hold, dry) = current_hold(user, options.dry_run);
   match hold {
      Some(mut hold) => {
         let confirmed = STATE.with_borrow_mut(|state| {
            if status == hold.target {
               state.confirmed = true;
            }
            state.confirmed
         });
         if logic::touches(&hold, &status, confirmed) {
            hold.touched = true;
            keep(user, Some(&hold), dry);
            say(Level::Info, &format!("you changed your status to {status} while playing: it stays when the game ends"));
         }
      },
      None => {
         let changed = STATE.with_borrow_mut(|state| {
            let changed = state.game.is_some()
               && !state.tried
               && logic::picked_while_starting(state.start_status.as_deref(), Some(&status));
            if changed {
               state.tried = true;
            }
            changed
         });
         if changed {
            say(Level::Info, &format!("you picked {status} while the game started: left alone for this game"));
         }
      },
   }
}

/// The status you picked, as Discord has it now.
async fn picked() -> Result<String, String> {
   let response = get("/users/@me/settings".to_owned()).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("HTTP {}", response.status));
   }
   let json = Value::parse(&response.body).ok_or("no JSON")?;
   text(&json, "status").ok_or_else(|| "no status".to_owned())
}

async fn set(status: &str) -> Result<(), String> {
   let response = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(logic::body(status)),
   })
   .await
   .map_err(|err| err.name().to_owned())?;
   if response.status == 200 { Ok(()) } else { Err(format!("HTTP {}", response.status)) }
}

fn label(status: &str) -> &'static str {
   match status {
      "online" => "Online",
      "idle" => "Idle",
      "dnd" => "Do Not Disturb",
      "invisible" => "Invisible",
      _ => "your status",
   }
}

async fn start(user: u64, game: &str, options: &Options) {
   let status = match picked().await {
      Ok(status) => status,
      Err(err) => {
         say(Level::Warn, &format!("could not read your status: {err}"));
         RETRY_AT.set(now() + RETRY_MS);
         STATE.with_borrow_mut(|state| state.tried = false);
         return;
      },
   };
   // Settings go out as the account in front; a switch while Discord answered stops it.
   if current_user() != Some(user) {
      STATE.with_borrow_mut(|state| state.tried = false);
      return;
   }
   let start_status = STATE.with_borrow(|state| state.start_status.clone());
   if logic::picked_while_starting(start_status.as_deref(), Some(&status)) {
      say(Level::Info, &format!("playing {game}: you picked {} while it started, so it stays", label(&status)));
      return;
   }
   let target = options.status_to_set.status();
   let Some(previous) = logic::set_aside(&status, options.invisible, target) else {
      say(Level::Info, &format!("playing {game}: left alone, you're {}", label(&status)));
      return;
   };
   let hold = Hold { previous: previous.to_owned(), since: now(), touched: false, target: target.to_owned() };
   // Reports from before the change (and a dry run's, which never changes) don't count as yours.
   STATE.with_borrow_mut(|state| state.confirmed = false);
   if options.dry_run {
      say(Level::Info, &format!("dry run: would set {} for {game} (now {})", label(target), label(previous)));
      keep(user, Some(&hold), true);
      return;
   }
   // Kept before the change, so a crash or a lost answer still knows what to put back.
   if !keep(user, Some(&hold), false) {
      say(Level::Warn, "could not keep what to put back, so nothing changed");
      return;
   }
   let result = set(target).await;
   if current_user() != Some(user) {
      // Settings go out as the account in front: a switch while it saved may have changed the
      // other account. The hold stays with this one.
      toast(&format!("You switched accounts while {} was set: check each account's status", label(target)));
   }
   match result {
      Ok(()) => {
         say(Level::Info, &format!("{} while you play {game} (was {})", label(target), label(previous)));
         if options.notify {
            toast(&format!("{} while you play {game}", label(target)));
         }
      },
      Err(err) => {
         // The change may have gone through with its answer lost: forget the hold only when
         // Discord still has what it had before.
         if current_user() == Some(user) && picked().await.is_ok_and(|now| now == status) {
            keep(user, None, false);
         }
         RETRY_AT.set(now() + RETRY_MS);
         say(Level::Warn, &format!("could not set {}: {err}", label(target)));
      },
   }
}

async fn end(user: u64, hold: Hold, dry: bool, options: &Options) {
   if hold.touched {
      keep(user, None, dry);
      say(Level::Info, "game over: you changed your status while playing, so it stays");
      return;
   }
   if dry {
      keep(user, None, true);
      say(Level::Info, &format!("dry run: game over, would put {} back", label(&hold.previous)));
      return;
   }
   let status = match picked().await {
      Ok(status) => status,
      Err(err) => {
         say(Level::Warn, &format!("could not read your status: {err}"));
         RETRY_AT.set(now() + RETRY_MS);
         return;
      },
   };
   if current_user() != Some(user) {
      return;
   }
   let Some(previous) = logic::put_back(&hold, &status) else {
      keep(user, None, false);
      say(Level::Info, &format!("game over: you're {} now, so it stays", label(&status)));
      return;
   };
   let result = set(&previous).await;
   if current_user() != Some(user) {
      // It may have gone to the account now in front: the hold stays, so the next check (with
      // this account in front again) reads its status and puts it back if still needed.
      toast("You switched accounts while your status went back: check each account's status");
      RETRY_AT.set(now() + RETRY_MS);
      return;
   }
   match result {
      Ok(()) => {
         keep(user, None, false);
         say(Level::Info, &format!("game over: {} again", label(&previous)));
         if options.notify {
            toast(&format!("Game over: {} again", label(&previous)));
         }
      },
      Err(err) => {
         RETRY_AT.set(now() + RETRY_MS);
         say(Level::Warn, &format!("could not put {} back: {err}", label(&previous)));
      },
   }
}

async fn tick() {
   let options = Options::load();
   let Some(user) = current_user() else { return };
   let at = now();
   if at < RETRY_AT.get() {
      return;
   }
   let (hold, dry) = current_hold(user, options.dry_run);
   let (game, game_since, quiet_since, tried, seen_for, started) = STATE.with_borrow(|state| {
      (state.game.clone(), state.game_since, state.quiet_since, state.tried, state.seen_for, state.started)
   });
   if seen_for != Some(user) {
      // Nothing seen for the account in front yet.
      return;
   }
   match logic::step(started, hold.as_ref(), game_since, quiet_since, tried, at, options.start_ms(), options.end_ms()) {
      Step::Wait => {},
      Step::Start => {
         STATE.with_borrow_mut(|state| state.tried = true);
         if let Some(game) = game {
            start(user, &game, &options).await;
         }
      },
      Step::End => {
         if let Some(hold) = hold {
            end(user, hold, dry, &options).await;
         }
      },
      Step::Forget => {
         keep(user, None, dry);
         say(Level::Info, "forgot a status older than a day without changing anything");
      },
   }
}

struct GameDnd;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   enabled: false,
   warning: "Changes your status on Discord while you play",
   description: "Do Not Disturb While Gaming: your status goes to the one you pick while you play, and back after",
   version: "0.2.0",
   author: "Halo",
   tags: Hook,
)]
impl Plugin for GameDnd {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (hook, event) in [(Hook::Ready, Event::Ready.name()), (Hook::Sessions, "SESSIONS_REPLACE")] {
         match subscribe(hook.into(), event, all()) {
            Ok(subscription) => hooks.push(subscription),
            Err(GatewayError::NotInThisBuild) => return Err(format!("{event} is not in this Discord build")),
            Err(err) => return Err(format!("{event}: {}", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.started = now();
      });
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::DryRun) {
         // A dry run's pretend hold never becomes a real one, or the other way round.
         STATE.with_borrow_mut(|state| {
            state.dry = None;
            state.tried = false;
         });
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let mine = text(&json, "session_id");
            STATE.with_borrow_mut(|state| state.mine = mine);
            if let Some(sessions) = json.get("sessions") {
               take(sessions_of(&sessions));
            }
         },
         Hook::Sessions => take(sessions_of(&json)),
         Hook::Tick => {},
      }
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Tick {
         loop {
            sleep(TICK_MS).await;
            tick().await;
         }
      }
   }
}
