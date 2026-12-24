//! Keyboard Sounds (Equicord's KeyboardSounds): a click as you type.
//!
//! The original heard every key press in Discord and played the OperaGX or osu!
//! pack. A HaloCord plugin cannot hear raw keys, so this one listens to the
//! message box instead: typing clicks, deleting clicks lower, and sending plays
//! a click too. The OperaGX sounds are WAV files fetched once at start, which is
//! the only kind the sound call plays, so the osu! pack (MP3) cannot be offered.

mod logic;

use std::cell::RefCell;

use logic::{
   Dice,
   Kind,
};
use sunbird::plugin::{
   http::{
      Method,
      Request,
      fetch,
   },
   log::{
      Level,
      write,
   },
   messages::{
      ComposerHook,
      hook_composer_changes,
   },
   types::{
      ComposerText,
      Place,
   },
   ui::play_sound,
};
const BASE: &str = "https://github.com/Equicord/Equibored/raw/main/sounds/keyboardSounds/operagx/";
const CLICKS: [&str; 3] = ["click1.wav", "click2.wav", "click3.wav"];
const AGENT: &str = "HaloCord-KeyboardSounds/0.1";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "volume",
      title = "Volume",
      description = "How loud the key clicks are, in percent",
      default = 100.0
   )]
   volume: f64,
}

#[derive(Default)]
struct State {
   _hook:     Option<ComposerHook>,
   last:      String,
   clicks:    Vec<Vec<u8>>,
   back_space: Vec<Vec<u8>>,
   dice:      Option<Dice>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

async fn wav(name: &str) -> Option<Vec<u8>> {
   let reply = fetch(Request {
      method:  Method::Get,
      url:     format!("{BASE}{name}"),
      headers: vec![("User-Agent".to_owned(), AGENT.to_owned())],
      body:    None,
   })
   .await
   .ok()?;
   if (200..300).contains(&reply.status) && logic::is_wav(&reply.body) {
      Some(reply.body)
   } else {
      None
   }
}

fn play(kind: Kind) {
   let volume = logic::volume(Options::load().volume);
   if volume == 0 {
      return;
   }
   STATE.with_borrow_mut(|state| {
      let bucket = match kind {
         Kind::Deleted => {
            if state.back_space.is_empty() { &state.clicks } else { &state.back_space }
         },
         Kind::Typed | Kind::Sent => &state.clicks,
      };
      let Some(dice) = state.dice.as_mut() else { return };
      let Some(at) = dice.pick(bucket.len()) else { return };
      if let Some(bytes) = bucket.get(at) {
         let _ = play_sound(Some(bytes), volume);
      }
   });
}

struct KeyboardSounds;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, http],
   enabled: false,
   description: "Keyboard Sounds: OperaGX clicks as you type in the message box",
   version: "0.1.1",
   author: "HaloCord (from Equicord's KeyboardSounds by HypedDomi and Etorix)",
)]
impl Plugin for KeyboardSounds {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._hook = Some(hook_composer_changes(0)));
      let mut clicks = Vec::new();
      for name in CLICKS {
         match wav(name).await {
            Some(bytes) => clicks.push(bytes),
            None => write(Level::Warn, &format!("keyboard-sounds: no sound for {name}")),
         }
      }
      let back = wav("backspace.wav").await;
      STATE.with_borrow_mut(|state| {
         state.clicks = clicks;
         state.back_space = back.into_iter().collect();
         state.dice = Some(Dice::new(sunbird::plugin::host::now()));
      });
      Ok(())
   }

   async fn composer_changed(_tag: u32, composer: ComposerText, _place: Place) {
      let changed = STATE.with_borrow_mut(|state| {
         let changed = logic::kind(&state.last, &composer.text);
         state.last = composer.text.clone();
         changed
      });
      if let Some(kind) = changed {
         play(kind);
      }
   }
}
