//! HaloCord Engine: Halo's voice features on Phoenix, through the native library in `native/`.
//!
//! - Stereo loader: the microphone's bit rate up to 510 kbit/s on the microphone's encoder only
//!   (Discord's own put back when switched off), paired with Phoenix's "studio" input profile
//!   (echo cancellation, noise suppression and auto gain off), Halo's earlier profile put back
//!   when switched off.
//! - HaloAudio on the microphone: sixteen-band equalizer with HaloAudio's presets, reverb, and a
//!   switch that sends silence. On call voices: a boost to 1000%, an off switch, a pan for stereo
//!   voices.
//! - MicSpamGuard (dynamic volume, holding extreme loudness at silence) and Force Mono (every
//!   call voice in both ears alike), for this account alone.
//! - "Measure the microphone" logs once a second what Discord encodes and decodes.
//!
//! Until "Voice engine" or measuring is on, the library is never loaded.

mod logic;

use std::cell::{
   Cell,
   RefCell,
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
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
   storage,
};
use sunbird_sdk::Event;

use crate::logic::Wanted;

/// The library's SHA-256, written by `build-native.sh` next to this file.
const SHA256: &str = include_str!("../native.sha256");
/// Never fetched: Sunbird uses the copy saved as `native/<sha256>.so` in its home when its hash
/// matches. Without one it would fetch this URL, which curl rejects as malformed (a bracketed
/// host that is no IPv6 address) before any lookup, proxy or connection.
const URL: &str = "https://[hc-halo-engine]/libhc_halo_engine_native.so";
/// Where the input profile you had before "studio" is kept, so it comes back even after a restart.
const PREVIOUS_PROFILE: &str = "previousInputProfile";
/// Tries at putting the studio profile on after each READY, the commands answering only once an
/// account is signed in; waits of 2, 4, 6 ... s between them, about 1.5 minutes in all.
const STUDIO_TRIES: u32 = 8;
const STUDIO_WAIT_MS: u32 = 2_000;
/// After the studio profile is on, one look again this much later, in case Discord put its saved
/// profile back once the session settled.
const STUDIO_RECHECK_MS: u32 = 30_000;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Studio,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Bitrate {
   #[choice(value = "discord", label = "Discord's own")]
   Discord,
   #[choice(value = "64", label = "64 kbit/s")]
   K64,
   #[choice(value = "128", label = "128 kbit/s")]
   K128,
   #[choice(value = "256", label = "256 kbit/s")]
   K256,
   #[choice(value = "384", label = "384 kbit/s")]
   K384,
   #[choice(value = "510", label = "510 kbit/s")]
   K510,
}

impl Bitrate {
   const fn kbps(self) -> u32 {
      match self {
         Self::Discord => 0,
         Self::K64 => 64,
         Self::K128 => 128,
         Self::K256 => 256,
         Self::K384 => 384,
         Self::K510 => 510,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Preset {
   #[choice(value = "0", label = "Flat")]
   Flat,
   #[choice(value = "1", label = "Bass")]
   Bass,
   #[choice(value = "2", label = "Treble")]
   Treble,
   #[choice(value = "3", label = "Warm")]
   Warm,
   #[choice(value = "4", label = "Podcast")]
   Podcast,
   #[choice(value = "5", label = "V-Shape")]
   VShape,
   #[choice(value = "6", label = "Telephone")]
   Telephone,
   #[choice(value = "7", label = "Custom")]
   Custom,
}

impl Preset {
   const fn index(self) -> usize {
      match self {
         Self::Flat => 0,
         Self::Bass => 1,
         Self::Treble => 2,
         Self::Warm => 3,
         Self::Podcast => 4,
         Self::VShape => 5,
         Self::Telephone => 6,
         Self::Custom => logic::CUSTOM,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Width {
   #[choice(value = "3", label = "0.3")]
   Q03,
   #[choice(value = "10", label = "1")]
   Q1,
   #[choice(value = "20", label = "2")]
   Q2,
   #[choice(value = "40", label = "4")]
   Q4,
   #[choice(value = "60", label = "6")]
   Q6,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Size {
   #[choice(value = "2", label = "0.2 s")]
   S02,
   #[choice(value = "10", label = "1 s")]
   S1,
   #[choice(value = "20", label = "2 s")]
   S2,
   #[choice(value = "40", label = "4 s")]
   S4,
   #[choice(value = "60", label = "6 s")]
   S6,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Tone {
   #[choice(value = "1500", label = "1.5 kHz")]
   T1500,
   #[choice(value = "4000", label = "4 kHz")]
   T4000,
   #[choice(value = "7000", label = "7 kHz")]
   T7000,
   #[choice(value = "12000", label = "12 kHz")]
   T12000,
   #[choice(value = "16000", label = "16 kHz")]
   T16000,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Boost {
   #[choice(value = "100", label = "100%")]
   B100,
   #[choice(value = "150", label = "150%")]
   B150,
   #[choice(value = "200", label = "200%")]
   B200,
   #[choice(value = "300", label = "300%")]
   B300,
   #[choice(value = "500", label = "500%")]
   B500,
   #[choice(value = "1000", label = "1000%")]
   B1000,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Pan {
   #[choice(value = "0", label = "Hard left")]
   HardLeft,
   #[choice(value = "50", label = "Left")]
   Left,
   #[choice(value = "75", label = "A little left")]
   LittleLeft,
   #[choice(value = "100", label = "Centre")]
   Centre,
   #[choice(value = "125", label = "A little right")]
   LittleRight,
   #[choice(value = "150", label = "Right")]
   Right,
   #[choice(value = "200", label = "Hard right")]
   HardRight,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Unmute {
   // HaloCord's "Off (stay held)" is left out: a decoder freed and made again for someone else at
   // once could carry a hold over that would never end.
   #[choice(value = "3", label = "3 seconds")]
   S3,
   #[choice(value = "5", label = "5 seconds")]
   S5,
   #[choice(value = "10", label = "10 seconds")]
   S10,
   #[choice(value = "30", label = "30 seconds")]
   S30,
   #[choice(value = "60", label = "1 minute")]
   M1,
   #[choice(value = "120", label = "2 minutes")]
   M2,
   #[choice(value = "300", label = "5 minutes")]
   M5,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Extreme {
   #[choice(value = "90", label = "90")]
   E90,
   #[choice(value = "92", label = "92")]
   E92,
   #[choice(value = "94", label = "94")]
   E94,
   #[choice(value = "96", label = "96")]
   E96,
   #[choice(value = "98", label = "98")]
   E98,
   #[choice(value = "99", label = "99")]
   E99,
   #[choice(value = "100", label = "100")]
   E100,
}

/// A choice's saved value as a number.
fn number(value: &str) -> u32 {
   value.parse().unwrap_or(0)
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "engine",
      title = "Voice engine",
      description = "Runs everything below in Discord's voice engine. Off, Discord's voice is left exactly as it is. Change it only outside calls.",
      default = false
   )]
   engine:             bool,
   #[setting(
      key = "bitrate",
      title = "Stereo loader: microphone bit rate",
      description = "How much detail your microphone keeps in calls. Only your microphone's encoder, never Go Live's sound. Discord's own comes back when switched off.",
      default = Bitrate::K510
   )]
   bitrate:            Bitrate,
   #[setting(
      key = "studio",
      title = "Stereo loader: studio input",
      description = "HaloCord's studio input profile while the engine is on: no echo cancelling, noise suppression or auto gain. Your earlier profile comes back when switched off.",
      default = true
   )]
   studio:             bool,
   #[setting(key = "micOff", title = "HaloAudio: turn my microphone off", description = "It sends silence, while Discord still shows you unmuted.", default = false)]
   mic_off:            bool,
   #[setting(key = "eqEnabled", title = "HaloAudio: microphone equalizer", description = "Sixteen bands, 25 Hz to 16 kHz.", default = false)]
   eq_on:              bool,
   #[setting(key = "eqPreset", title = "HaloAudio: equalizer preset", description = "Custom uses the bands typed below.", default = Preset::Custom)]
   preset:             Preset,
   #[setting(
      key = "eqBands",
      title = "HaloAudio: custom bands",
      description = "HaloAudio's sixteen as JSON, [{\"f\":25,\"g\":0}, ...], each gain -12 to 12 dB, or sixteen numbers. Anything else is flat.",
      default = ""
   )]
   bands:              String,
   #[setting(key = "eqQ", title = "HaloAudio: band width (Q)", description = "Higher is narrower.", default = Width::Q1)]
   q:                  Width,
   #[setting(key = "micReverb", title = "HaloAudio: microphone reverb (%)", description = "How much room your voice gets, 0 to 100; 0 is off.", default = 0.0)]
   reverb:             f64,
   #[setting(key = "micReverbSize", title = "HaloAudio: reverb size", description = "How long its tail rings.", default = Size::S2)]
   reverb_size:        Size,
   #[setting(key = "micReverbTone", title = "HaloAudio: reverb tone", description = "How bright its tail is.", default = Tone::T7000)]
   reverb_tone:        Tone,
   #[setting(key = "speakerOff", title = "HaloAudio: turn call voices off", description = "Call voices don't play for you. Soundboard sounds still do.", default = false)]
   speaker_off:        bool,
   #[setting(key = "outputBoost", title = "HaloAudio: output boost", description = "Every call voice louder, on top of their own volumes. Loud boosts clip.", default = Boost::B100)]
   boost:              Boost,
   #[setting(key = "speakerPan", title = "HaloAudio: speaker pan", description = "Where call voices play; only voices Discord decodes in stereo move.", default = Pan::Centre)]
   speaker_pan:        Pan,
   #[setting(key = "spamGuard", title = "MicSpamGuard", description = "Evens out how loud people are, and holds someone blasting extreme loudness at silence for you alone until they've been quiet a while.", default = true)]
   spam:               bool,
   #[setting(key = "autoMute", title = "MicSpamGuard: hold extreme loudness at silence", description = "", default = true)]
   spam_mute:          bool,
   #[setting(key = "threshold", title = "MicSpamGuard: extreme loudness", description = "How loud counts as extreme, on the meter's scale; higher is more extreme.", default = Extreme::E99)]
   spam_threshold:     Extreme,
   #[setting(key = "sensitivity", title = "MicSpamGuard: hold sensitivity (1 to 10)", description = "Higher holds sooner: 3 waits for 1.6 s of it, 10 for 0.2 s.", default = 3.0)]
   spam_sensitivity:   f64,
   #[setting(key = "autoUnmute", title = "MicSpamGuard: let go after", description = "How long they must be quiet.", default = Unmute::S3)]
   spam_unmute:        Unmute,
   #[setting(key = "dynamicUserVolume", title = "MicSpamGuard: dynamic volume", description = "Turns loud people down and quiet ones up, smoothly, back to their own volume when they stop.", default = true)]
   dynamic:            bool,
   #[setting(key = "forceMono", title = "Force Mono", description = "Every call voice plays the same in both ears, so nobody can pan or widen their sound at you.", default = false)]
   force_mono:         bool,
   #[setting(
      key = "measure",
      title = "Measure the microphone",
      description = "Log your microphone's level, its bit rate and the call voices decoded once a second while in a call",
      default = false
   )]
   measure:            bool,
}

impl Options {
   fn wanted(&self) -> Wanted {
      #[expect(clippy::cast_precision_loss, reason = "small numbers")]
      let tenths = |value: u32| value as f32 / 10.0;
      #[expect(clippy::cast_precision_loss, reason = "small numbers")]
      let pan = (number(self.speaker_pan.as_str()) as f32 - 100.0) / 100.0;
      #[expect(clippy::cast_precision_loss, reason = "small numbers")]
      let tone = number(self.reverb_tone.as_str()) as f32;
      Wanted {
         engine:             self.engine,
         measure:            self.measure,
         bitrate_kbps:       self.bitrate.kbps(),
         mic_off:            self.mic_off,
         eq_on:              self.eq_on,
         preset:             self.preset.index(),
         bands:              self.bands.clone(),
         q:                  tenths(number(self.q.as_str())),
         reverb_percent:     self.reverb,
         reverb_seconds:     tenths(number(self.reverb_size.as_str())),
         reverb_tone:        tone,
         speaker_off:        self.speaker_off,
         boost_percent:      number(self.boost.as_str()),
         speaker_pan:        pan,
         spam:               self.spam,
         spam_mute:          self.spam_mute,
         spam_threshold:     number(self.spam_threshold.as_str()),
         spam_sensitivity:   self.spam_sensitivity,
         spam_unmute:        number(self.spam_unmute.as_str()),
         dynamic:            self.dynamic,
         // MicSpamGuard's dynamic volume: fixed tuning, not settings.
         dynamic_target:     55,
         dynamic_ratio:      4,
         dynamic_reduce:     15,
         dynamic_raise:      9,
         dynamic_response:   250,
         dynamic_gate:       42,
         force_mono:         self.force_mono,
      }
   }
}

thread_local! {
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
   /// Bumped by each READY, so an older READY's tries stop.
   static READY: Cell<u64> = const { Cell::new(0) };
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

async fn library() -> Option<u32> {
   if let Some(id) = LIBRARY.get() {
      return Some(id);
   }
   match load(URL.to_owned(), SHA256.trim().to_owned()).await {
      Ok(id) => {
         LIBRARY.set(Some(id));
         Some(id)
      },
      Err(err) => {
         write(Level::Warn, &format!("engine: native library not loaded: {err}"));
         None
      },
   }
}

fn send(id: u32, text: &str) {
   match call(id, "hc_engine_set", text.as_bytes()) {
      Ok(Some(reply)) if reply == b"ok" => {},
      Ok(reply) => {
         let text = reply.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
         write(Level::Warn, &format!("engine: settings not taken: {}", text.unwrap_or_default()));
      },
      Err(err) => write(Level::Warn, &format!("engine: settings not taken: {err}")),
   }
}

/// What a try at the studio profile found.
enum Studio {
   /// Set, from the profile named.
   Set(String),
   Already,
   /// Not now, and why: no account signed in yet, or a command refused.
   NotYet(String),
}

async fn current_profile() -> Result<String, String> {
   match command("voice_input_profile".to_owned(), "{}".to_owned()).await {
      Ok(json) => logic::profile_of(&json).ok_or_else(|| "no profile in the answer".to_owned()),
      Err(err) => Err(format!("input profile not read: {err}")),
   }
}

async fn set_profile(profile: &str) -> Result<(), String> {
   let args = format!("{{\"profile\":\"{profile}\"}}");
   match command("set_voice_input_profile".to_owned(), args).await {
      Ok(_) => Ok(()),
      Err(err) => Err(format!("input profile {profile} not set: {err}")),
   }
}

/// Puts Phoenix on its studio profile, keeping the one it was on.
async fn studio_on() -> Studio {
   let profile = match current_profile().await {
      Ok(profile) => profile,
      Err(err) => return Studio::NotYet(err),
   };
   if profile == "studio" {
      return Studio::Already;
   }
   if storage::get(PREVIOUS_PROFILE).is_none() && storage::set(PREVIOUS_PROFILE, &format!("\"{profile}\"")).is_err() {
      return Studio::NotYet("the earlier profile could not be kept".to_owned());
   }
   match set_profile("studio").await {
      Ok(()) => Studio::Set(profile),
      Err(err) => Studio::NotYet(err),
   }
}

/// Puts back the profile kept by [`studio_on`], if Phoenix is still on studio. The kept profile is
/// forgotten only once that is done or Phoenix is already off studio; after a failed command it
/// stays, and the next READY tries again.
async fn studio_off() {
   let Some(kept) = storage::get(PREVIOUS_PROFILE) else {
      return;
   };
   let previous = kept.trim().trim_matches('"').to_owned();
   let usable = !previous.is_empty() && previous.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
   match current_profile().await {
      Ok(profile) if profile == "studio" && usable => {
         match set_profile(&previous).await {
            Ok(()) => write(Level::Info, &format!("engine: input profile {previous} again")),
            Err(err) => {
               write(Level::Warn, &format!("engine: {err}; tried again after the next READY"));
               return;
            },
         }
      },
      Ok(_) => {},
      Err(err) => {
         write(Level::Warn, &format!("engine: {err}; tried again after the next READY"));
         return;
      },
   }
   storage::delete(PREVIOUS_PROFILE);
}

fn wants_studio() -> bool {
   let options = Options::load();
   options.engine && options.studio
}

/// After READY `generation`: puts the studio profile on, trying again while the commands aren't
/// answering yet, then looks once more a little later. Stops when a newer READY takes over or the
/// setting goes off.
async fn studio_after_ready(generation: u64) {
   if READY.get() == generation && !wants_studio() {
      // A profile left to put back by a switch-off whose command failed.
      studio_off().await;
      return;
   }
   let current = || READY.get() == generation && wants_studio();
   for attempt in 1..=STUDIO_TRIES {
      if !current() {
         return;
      }
      match studio_on().await {
         Studio::Set(was) => {
            write(Level::Info, &format!("engine: input profile studio after READY (was {was}, try {attempt})"));
            break;
         },
         Studio::Already => {
            write(Level::Info, &format!("engine: input profile already studio after READY (try {attempt})"));
            break;
         },
         Studio::NotYet(err) if attempt == STUDIO_TRIES => {
            write(Level::Warn, &format!("engine: studio input profile not set after READY, {STUDIO_TRIES} tries: {err}"));
            return;
         },
         Studio::NotYet(_) => sleep(STUDIO_WAIT_MS * attempt).await,
      }
   }
   sleep(STUDIO_RECHECK_MS).await;
   if !current() {
      return;
   }
   match studio_on().await {
      Studio::Set(was) => write(Level::Info, &format!("engine: Discord put the input profile back to {was}; studio again")),
      Studio::Already => {},
      Studio::NotYet(err) => write(Level::Warn, &format!("engine: studio input profile not checked again: {err}")),
   }
}

/// `at_start`: before READY the commands may not answer yet, which READY's own tries cover, so a
/// miss then is only noted.
async fn apply(options: &Options, at_start: bool) {
   if options.engine && options.studio {
      match studio_on().await {
         Studio::Set(was) => write(Level::Info, &format!("engine: input profile studio (was {was})")),
         Studio::Already => {},
         Studio::NotYet(err) if at_start => {
            write(Level::Info, &format!("engine: studio input profile waits for READY ({err})"));
         },
         Studio::NotYet(err) => write(Level::Warn, &format!("engine: {err}")),
      }
   } else {
      studio_off().await;
   }
   let wanted = options.wanted();
   if !wanted.engine && !wanted.measure && LIBRARY.get().is_none() {
      return;
   }
   let Some(id) = library().await else {
      return;
   };
   send(id, &logic::lines(&wanted));
}

struct Engine;

#[sunbird_sdk::plugin(
   platform: "linux",
   settings: Options,
   grants: [native, discord_write, gateway],
   description: "HaloCord's voice engine: the stereo loader's bit rate and studio input, HaloAudio's microphone equalizer, reverb and silence switch, call voice boost, MicSpamGuard and Force Mono",
   version: "0.2.1",
   author: "Halo",
   tags: Hook,
)]
impl Plugin for Engine {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      // Each READY (start, account switch, a reconnect that isn't resumed) puts studio on again:
      // at a start before sign-in the commands don't answer yet.
      let ready = subscribe(Hook::Ready.into(), Event::Ready.name(), all).map_err(|err| err.name().to_owned())?;
      HOOKS.with_borrow_mut(|hooks| hooks.push(ready));
      apply(&Options::load(), true).await;
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      apply(&settings, false).await;
   }

   async fn gateway_event(tag: Hook, _payload: &Payload) {
      if tag == Hook::Ready {
         let generation = READY.get() + 1;
         READY.set(generation);
         // Commands wait outside the gateway's own hook.
         defer(Hook::Studio.into(), generation);
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      if tag == Hook::Studio {
         studio_after_ready(id).await;
      }
   }
}
