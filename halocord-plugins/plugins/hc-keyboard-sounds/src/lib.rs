//! Keyboard Sounds (Equicord's KeyboardSounds): a sound from the `OperaGX` or osu! pack as you type.
//!
//! The original heard every key press in Discord. A plugin here hears the message box change
//! instead, so typing, deleting and sending each make their sound, and the keys that change no text
//! (Caps Lock and the arrows, which only osu! has sounds for) stay silent.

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

const BASE: &str = "https://github.com/Equicord/Equibored/raw/main/sounds/keyboardSounds/";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum SoundPack {
   #[choice(value = "operagx", label = "OperaGX")]
   OperaGx,
   #[choice(value = "osu", label = "osu!")]
   Osu,
}

impl SoundPack {
   const fn typed(self) -> &'static [&'static str] {
      match self {
         Self::OperaGx => &["operagx/click1.wav", "operagx/click2.wav", "operagx/click3.wav"],
         Self::Osu => {
            &["osu/key-press-1.mp3", "osu/key-press-2.mp3", "osu/key-press-3.mp3", "osu/key-press-4.mp3"]
         },
      }
   }

   const fn deleted(self) -> &'static [&'static str] {
      match self {
         Self::OperaGx => &["operagx/backspace.wav"],
         Self::Osu => &["osu/key-delete.mp3"],
      }
   }

   const fn sent(self) -> &'static [&'static str] {
      match self {
         Self::OperaGx => &[],
         Self::Osu => &["osu/key-confirm.mp3"],
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "volume",
      title = "Volume",
      description = "How loud the key clicks are, in percent",
      default = 100.0
   )]
   volume: f64,
   #[setting(
      key = "soundPack",
      title = "Sound pack",
      description = "Which sounds the keys make",
      default = SoundPack::OperaGx
   )]
   pack:   SoundPack,
}

#[derive(Default)]
struct State {
   _hook:   Option<ComposerHook>,
   last:    String,
   clicks:  Vec<Vec<u8>>,
   deletes: Vec<Vec<u8>>,
   sends:   Vec<Vec<u8>>,
   dice:    Option<Dice>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

async fn sound(name: &str) -> Option<Vec<u8>> {
   let reply = fetch(Request {
      method:  Method::Get,
      url:     format!("{BASE}{name}"),
      headers: Vec::new(),
      body:    None,
   })
   .await
   .ok()?;
   ((200..300).contains(&reply.status) && logic::is_sound(&reply.body)).then_some(reply.body)
}

async fn sounds(names: &[&str]) -> Vec<Vec<u8>> {
   let mut found = Vec::new();
   for name in names {
      match sound(name).await {
         Some(bytes) => found.push(bytes),
         None => write(Level::Warn, &format!("keyboard-sounds: no sound for {name}")),
      }
   }
   found
}

async fn load(pack: SoundPack) {
   let clicks = sounds(pack.typed()).await;
   let deletes = sounds(pack.deleted()).await;
   let sends = sounds(pack.sent()).await;
   if Options::load().pack != pack {
      return;
   }
   STATE.with_borrow_mut(|state| {
      state.clicks = clicks;
      state.deletes = deletes;
      state.sends = sends;
      state.dice = Some(Dice::new(sunbird::plugin::host::now()));
   });
}

fn play(kind: Kind) {
   let volume = logic::volume(Options::load().volume);
   if volume == 0 {
      return;
   }
   STATE.with_borrow_mut(|state| {
      let bucket = match kind {
         Kind::Deleted if !state.deletes.is_empty() => &state.deletes,
         Kind::Sent if !state.sends.is_empty() => &state.sends,
         _ => &state.clicks,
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
   description: "Keyboard Sounds: OperaGX or osu! sounds as you type in the message box",
   version: "0.2.0",
   author: "HaloCord (from Equicord's KeyboardSounds by HypedDomi and Etorix)",
)]
impl Plugin for KeyboardSounds {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._hook = Some(hook_composer_changes(0)));
      load(Options::load().pack).await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Pack {
         load(options.pack).await;
      }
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
