//! Clips from HaloCord Yapfast: Clip and Record buttons in the account row, and `/clip`, that ask
//! HaloBridge's desktop helper to save the last seconds of your stream or the stream you watch,
//! or to record it. Phoenix's own recorder is
//! Windows-only. Nothing is ever sent to a chat: each answer is a toast.
mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event as UiEvent,
};
use logic::{
   Ask,
   Kind,
};
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Choice as SettingChoice,
      Kind as SettingKind,
      Select,
      Spec,
      SwitchSpec,
   },
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
      toast,
   },
   voice,
};
use sunbird_sdk::Slot;

const NAME: &str = "hc-halo-clips";
const PAIR_HEADER: &str = "X-HaloCord-Sunbird";
const PLUGIN_HEADER: &str = "X-HaloCord-Sunbird-Plugin";
/// The storage key of the challenge the helper has to echo.
const CHALLENGE: &str = "challenge";

const SHOW_CLIP: &str = "showClip";
const SHOW_RECORD: &str = "showRecord";
const SHOW_WHEN: &str = "showWhen";
const SLASH: &str = "clipCommand";
const PORT: &str = "helperPort";
const CLIP_NOW: &str = "clipNow";
const RECORD_NOW: &str = "recordNow";
const WHEN_CALL: &str = "call";
const WHEN_ALWAYS: &str = "always";

const CLIP_TAG: u32 = 1;
const RECORD_TAG: u32 = 2;
const SLASH_TAG: u32 = 3;
const TICK: u32 = 10;
const WAIT: u32 = 11;
/// How often the call and the helper's recording are read in a call (and while recording).
const TICK_MS: u32 = 2_000;
/// Out of a call, the helper is asked this often (a recording may have started from a key).
const QUIET_MS: u64 = 10_000;

// Material Symbols Rounded: movie, radio_button_checked, stop.
const CLIP_ICON: &str = "M4 20q-.825 0-1.412-.587T2 18V6q0-.825.588-1.412T4 4l2 4h3L7 4h2l2 \
                         4h3l-2-4h2l2 4h3l-2-4h3q.825 0 1.413.588T22 6v12q0 .825-.587 1.413T20 20z";
const RECORD_ICON: &str = "M12 17q2.075 0 3.538-1.463T17 12t-1.463-3.537T12 7T8.463 8.463T7 \
                           12t1.463 3.538T12 17m0 5q-2.075 0-3.9-.788t-3.175-2.137T2.788 \
                           15.9T2 12t.788-3.9t2.137-3.175T8.1 2.788T12 2t3.9.788t3.175 \
                           2.137T21.213 8.1T22 12t-.788 3.9t-2.137 3.175t-3.175 2.138T12 22m0-2q3.35 \
                           0 5.675-2.325T20 12t-2.325-5.675T12 4T6.325 6.325T4 12t2.325 5.675T12 20";
const STOP_ICON: &str = "M6 16V8q0-.825.588-1.412T8 6h8q.825 0 1.413.588T18 8v8q0 .825-.587 \
                         1.413T16 18H8q-.825 0-1.412-.587T6 16";

struct Shown {
   node:     Node,
   _mounted: Mounted,
}

#[derive(Default)]
struct State {
   clip:      Option<Shown>,
   record:    Option<Shown>,
   /// The look the Record button has now (true: Stop recording).
   drawn:     bool,
   slash:     Option<Command>,
   challenge: String,
   in_call:   bool,
   recording: bool,
   asked:     u64,
   turn:      u64,
   /// The presses waiting for their file, by number: each has its own wait.
   waits:     BTreeMap<u64, Wait>,
   last_wait: u64,
   /// Files already said to be some press's, newest last, so no two presses claim one.
   claimed:   Vec<String>,
   /// Whether the helper answered as itself last time, so a change is logged once.
   answered:  Option<bool>,
}

/// A press waiting for the file it made.
#[derive(Clone)]
struct Wait {
   kind:     Kind,
   /// Before the baseline was read: files from before it are never this press's.
   pressed:  u64,
   /// When the helper took the press: the wait runs from here.
   taken:    u64,
   wait_ms:  u64,
   /// The newest file of that kind before the press, which is never this press's.
   baseline: Option<String>,
   /// Whether the baseline was read; without it only a file from after the press counts.
   known:    bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(level: Level, text: &str) {
   write(level, &format!("{NAME}: {text}"));
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn always() -> bool {
   matches!(settings::get(SHOW_WHEN), settings::Value::Text(when) if when == WHEN_ALWAYS)
}

fn helper_port() -> u16 {
   match settings::get(PORT) {
      settings::Value::Number(port) => logic::port(port),
      _ => logic::port(0.0),
   }
}

fn define() {
   let toggle = |key: &str, title: &str, description: &str| Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        SettingKind::Switch(SwitchSpec {
         default: true,
         holds:   None,
      }),
   };
   let button = |key: &str, title: &str, description: &str| Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        SettingKind::Button(None),
   };
   settings::define(&[
      toggle(SHOW_CLIP, "Clip button", "A button in the account row that saves the last 30 seconds of your stream, or of the stream you watch"),
      toggle(SHOW_RECORD, "Record button", "A button beside it that starts a recording, and stops and saves it when pressed again"),
      Spec {
         key:         SHOW_WHEN.to_owned(),
         title:       "Show the buttons".to_owned(),
         description: Some("Only in a call (and while a recording runs), or all the time".to_owned()),
         kind:        SettingKind::Select(Select {
            options: vec![
               SettingChoice {
                  value: WHEN_CALL.to_owned(),
                  label: "In a call".to_owned(),
               },
               SettingChoice {
                  value: WHEN_ALWAYS.to_owned(),
                  label: "Always".to_owned(),
               },
            ],
            default: WHEN_CALL.to_owned(),
         }),
      },
      toggle(SLASH, "/clip command", "Type /clip to save a clip, /clip record or /clip stop to record. Nothing is sent to the chat"),
      Spec {
         key:         PORT.to_owned(),
         title:       "Helper port".to_owned(),
         description: Some("Where HaloBridge's desktop helper listens (127.0.0.1), the same as HaloBridge's Helper port".to_owned()),
         kind:        SettingKind::Number(47836.0),
      },
      button(CLIP_NOW, "Clip now", "The same as the Clip button"),
      button(RECORD_NOW, "Record or stop now", "The same as the Record button"),
   ]);
}

fn look(tag: u32, recording: bool) -> Component {
   let (label, icon, active) = match (tag, recording) {
      (CLIP_TAG, _) => ("Clip the last 30 seconds", CLIP_ICON, false),
      (_, false) => ("Record", RECORD_ICON, false),
      (_, true) => ("Stop recording", STOP_ICON, true),
   };
   Component::Button(Button {
      label: label.to_owned(),
      icon: Some(Icon::Svg(format!(
         "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"currentColor\" d=\"{icon}\"/></svg>"
      ))),
      style: ButtonStyle::Icon,
      active,
      disabled: false,
   })
}

fn put(tag: u32, recording: bool) -> Option<Shown> {
   let node = match Node::create(tag, &look(tag, recording)) {
      Ok(node) => node,
      Err(err) => {
         log(Level::Info, &format!("no button: {}", err.name()));
         return None;
      },
   };
   match mount(Slot::AccountActions.name(), &node) {
      Ok(mounted) => Some(Shown {
         node,
         _mounted: mounted,
      }),
      Err(err) => {
         log(Level::Info, &format!("no button: {}", err.name()));
         None
      },
   }
}

/// Puts the buttons up or takes them down as the settings, the call and the recording say, and
/// gives Record the look of what it does now.
fn draw() {
   let (show_clip, show_record) = (switch(SHOW_CLIP, true), switch(SHOW_RECORD, true));
   let always = always();
   STATE.with_borrow_mut(|state| {
      let shown = logic::buttons_shown(always, state.in_call, state.recording);
      let recording = state.recording;
      if !(shown && show_clip) {
         state.clip = None;
      } else if state.clip.is_none() {
         // Record goes after Clip: it comes down and goes up again behind it.
         state.record = None;
         state.clip = put(CLIP_TAG, false);
      }
      if shown && show_record {
         match &state.record {
            Some(button) if state.drawn != recording => {
               if button.node.update(&look(RECORD_TAG, recording)).is_ok() {
                  state.drawn = recording;
               }
            },
            Some(_) => {},
            None => {
               state.record = put(RECORD_TAG, recording);
               state.drawn = recording;
            },
         }
      } else {
         state.record = None;
      }
   });
}

fn place_command() {
   STATE.with_borrow_mut(|state| state.slash = None);
   if !switch(SLASH, true) {
      return;
   }
   match register(SLASH_TAG, "clip", "Save the last 30 seconds of your stream or the one you watch (record, stop: a recording)", None) {
      Ok(command) => STATE.with_borrow_mut(|state| state.slash = Some(command)),
      Err(err) => log(Level::Info, &format!("no /clip: {err:?}")),
   }
}

/// A challenge nobody else can guess: how long short sleeps really take, and the clock.
async fn challenge() -> String {
   use std::hash::{
      BuildHasher,
      Hasher,
   };
   let mut wobble = format!("{}:{}", now(), current_user().unwrap_or(0));
   for _ in 0..24 {
      sleep(1).await;
      wobble.push_str(&now().to_string());
   }
   let half = |domain: u8| {
      let mut hasher = std::hash::RandomState::new().build_hasher();
      hasher.write_u8(domain);
      hasher.write(wobble.as_bytes());
      hasher.finish()
   };
   format!("{:016x}{:016x}", half(1), half(2))
}

/// The helper's answer, only when it proves it runs as you: it echoes the challenge in this
/// plugin's own storage file, from the port asked (Sunbird follows redirects).
async fn ask_helper(method: Method, route: &str) -> Option<Value> {
   let port = helper_port();
   let reply = fetch(Request {
      method,
      url: format!("http://127.0.0.1:{port}/sunbird/clips{route}"),
      headers: vec![(PAIR_HEADER.to_owned(), "1".to_owned()), (PLUGIN_HEADER.to_owned(), NAME.to_owned())],
      body: None,
   })
   .await;
   let json = match reply {
      Ok(reply) if reply.status == 200 => Value::parse(&String::from_utf8_lossy(&reply.body)),
      _ => None,
   };
   let challenge = STATE.with_borrow(|state| state.challenge.clone());
   let json = json.filter(|json| {
      let proof = json.get("proof").and_then(|proof| proof.text()).unwrap_or_default();
      !challenge.is_empty() && proof == challenge && json.get("port").and_then(|port| port.unsigned()) == Some(u64::from(port))
   });
   STATE.with_borrow_mut(|state| {
      let ok = json.is_some();
      if state.answered != Some(ok) {
         log(Level::Info, if ok { "the helper answers" } else { "the helper is not answering as itself" });
         state.answered = Some(ok);
      }
   });
   json
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|value| value.text()).unwrap_or_default()
}

/// Reads the call and whether the helper records, then draws.
async fn refresh(force: bool) {
   let in_call = voice::state().await.is_ok_and(|state| state.connected);
   // A helper that is not running is asked at the quiet pace, in a call too.
   let (recording, asked, silent) = STATE.with_borrow(|state| (state.recording, state.asked, state.answered == Some(false)));
   let time = now();
   if force || ((in_call || recording) && !silent) || time.saturating_sub(asked) >= QUIET_MS {
      let json = ask_helper(Method::Get, "").await;
      let recording = json.and_then(|json| json.get("recording")).and_then(|on| on.boolean()).unwrap_or(false);
      STATE.with_borrow_mut(|state| {
         state.recording = recording;
         state.asked = time;
      });
   }
   STATE.with_borrow_mut(|state| state.in_call = in_call);
   draw();
}

/// The newest finished file of `kind` in the clips folder (`Some(None)` for none, `None` when the
/// helper didn't answer), and when it was read.
async fn newest(kind: Kind) -> (Option<Option<Value>>, u64) {
   let json = ask_helper(Method::Get, &format!("?saved={}", kind.name())).await;
   let read = now();
   let saved = json.map(|json| json.get("saved").filter(|saved| Kind::of(&text(saved, "kind")) == Some(kind)));
   (saved, read)
}

/// Waits for the file press `me` made to show in the clips folder, then says it was saved, with
/// its name, length and size; or that it couldn't tell, once the helper's own time is up.
async fn wait_for(me: u64) {
   let Some(wait) = STATE.with_borrow(|state| state.waits.get(&me).cloned()) else {
      return;
   };
   let deadline = wait.taken + wait.wait_ms;
   loop {
      sleep(1_000).await;
      // The helper saves one of a kind at a time, in the order pressed: the oldest press waiting
      // for that kind takes the next new file, and the others wait their turn.
      let oldest = STATE.with_borrow(|state| state.waits.iter().find(|(_, other)| other.kind == wait.kind).map(|(id, _)| *id)) == Some(me);
      let (saved, read) = if oldest { newest(wait.kind).await } else { (None, now()) };
      let saved = saved.flatten().filter(|saved| {
         let name = text(saved, "name");
         !name.is_empty()
            && wait.baseline.as_deref() != Some(name.as_str())
            && STATE.with_borrow(|state| !state.claimed.contains(&name))
            && saved.get("ageMs").and_then(|age| age.unsigned()).is_some_and(|age| logic::accepts(wait.pressed, read, age, wait.known))
      });
      if let Some(saved) = saved {
         let name = text(&saved, "name");
         STATE.with_borrow_mut(|state| {
            state.claimed.push(name.clone());
            let extra = state.claimed.len().saturating_sub(16);
            state.claimed.drain(..extra);
         });
         let megabytes = saved.get("megabytes").and_then(|mb| mb.number()).unwrap_or(0.0);
         let seconds = saved.get("seconds").and_then(|seconds| seconds.number());
         say(&logic::saved(wait.kind, &name, seconds, megabytes));
         break;
      }
      if read >= deadline {
         say(&logic::unconfirmed(wait.kind));
         break;
      }
   }
   STATE.with_borrow_mut(|state| state.waits.remove(&me));
   if wait.kind == Kind::Recording {
      refresh(true).await;
   }
}

/// A toast, and the same line in the Sunbird console, which stays on this computer.
fn say(text: &str) {
   log(Level::Info, &format!("toast: {text}"));
   toast(text);
}

/// Asks the helper for `ask` and says what came of it.
async fn press(ask: Ask) {
   let pressed = now();
   let expected = if ask == Ask::Clip { Kind::Clip } else { Kind::Recording };
   let (before, _) = newest(expected).await;
   let known = before.is_some();
   let baseline = before.flatten().map(|saved| text(&saved, "name")).filter(|name| !name.is_empty());
   let Some(json) = ask_helper(Method::Post, &format!("/{}", ask.route())).await else {
      say("HaloBridge's desktop helper isn't answering");
      return;
   };
   let taken = now();
   let result = text(&json, "result");
   log(Level::Info, &format!("{}: {result}", ask.route()));
   let seconds = json.get("seconds").and_then(|seconds| seconds.unsigned());
   let said = logic::answered(ask, &result, &text(&json, "why"), seconds, &text(&json, "whose"));
   if let Some(now_said) = &said.now {
      say(now_said);
   }
   if ask != Ask::Clip {
      refresh(true).await;
   }
   if let Some((kind, wait_ms)) = said.wait {
      // Each waited for on its own, so a press or /clip returns at once and one save never
      // hides another.
      let me = STATE.with_borrow_mut(|state| {
         state.last_wait += 1;
         let me = state.last_wait;
         let same = kind == expected;
         state.waits.insert(me, Wait {
            kind,
            pressed,
            taken,
            wait_ms,
            baseline: if same { baseline.clone() } else { None },
            known: same && known,
         });
         me
      });
      defer(WAIT, me);
   }
}

/// What Record asks now: Stop while the button shows Stop recording (its last drawn look) or,
/// for the settings page's button, while the helper said it records, so a recording a key
/// already stopped is never started again by it.
fn record_button(shown: bool) -> Ask {
   let stop = STATE.with_borrow(|state| if shown { state.drawn } else { state.recording });
   if stop { Ask::Stop } else { Ask::Record }
}

fn restart() {
   let turn = STATE.with_borrow_mut(|state| {
      state.turn += 1;
      state.turn
   });
   defer(TICK, turn);
}

struct Clips;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [http, voice],
   description: "Clips: Clip and Record buttons in the account row and /clip, through HaloBridge's desktop helper",
   version: "0.1.1",
   author: "SickoHours",
)]
impl Plugin for Clips {
   async fn init() -> Result<(), String> {
      define();
      let challenge = challenge().await;
      if storage::set(CHALLENGE, &format!("\"{challenge}\"")).is_err() {
         log(Level::Warn, "could not keep the helper's challenge; the buttons can't reach it");
      } else {
         STATE.with_borrow_mut(|state| state.challenge = challenge);
      }
      place_command();
      // Storage reaches the disk just behind the call.
      sleep(300).await;
      restart();
      Ok(())
   }

   async fn setting_changed(key: String, _value: settings::Value) {
      match key.as_str() {
         SLASH => place_command(),
         SHOW_CLIP | SHOW_RECORD | SHOW_WHEN => draw(),
         _ => restart(),
      }
   }

   async fn setting_pressed(key: String) {
      match key.as_str() {
         CLIP_NOW => press(Ask::Clip).await,
         RECORD_NOW => press(record_button(false)).await,
         _ => {},
      }
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         TICK => {
            while STATE.with_borrow(|state| state.turn) == id {
               refresh(false).await;
               sleep(TICK_MS).await;
            }
         },
         WAIT => wait_for(id).await,
         _ => {},
      }
   }

   async fn command(tag: u32, args: String, _place: Place) -> Outcome {
      if tag == SLASH_TAG {
         match logic::slash(&args) {
            Some(ask) => press(ask).await,
            None => say("Type /clip, /clip record or /clip stop"),
         }
      }
      // Never a message: what happened is a toast.
      Outcome::None
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      match tag {
         CLIP_TAG => press(Ask::Clip).await,
         RECORD_TAG => press(record_button(true)).await,
         _ => {},
      }
   }
}
