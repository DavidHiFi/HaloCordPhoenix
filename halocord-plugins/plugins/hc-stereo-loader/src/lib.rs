//! Stereo Loader: true stereo microphone audio at up to 384 kbit/s, from 99f9's PhoenixStereo,
//! through the native library in `native/`.
//!
//! Phoenix's voice engine hands the microphone to Opus as mono. The PhoenixStereo hook the
//! library carries finds the encoder setup in `discord_media_core.dll` by pattern on every start
//! (never a fixed address) and keeps the left and right channels apart at a fixed 384 kbit/s,
//! with optional gain and encoder tuning. Because the hook locates its targets at runtime, it
//! survives Discord updates while it is enabled, which is why it lives in a plugin rather than
//! in the loader's startup.
//!
//! Until Stereo Loader is on, the native library is never loaded. The hook's own floating
//! overlay window is never shown: the wrapper always writes `ui_enabled=false` before loading
//! the hook. Its settings stay on the plugin page, with an optional input-profile shortcut.

mod logic;
mod profile;

use std::cell::Cell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
   types::Place,
};

use crate::logic::Wanted;

/// The library's SHA-256, written by `build-native.ps1` next to this file.
const SHA256: &str = include_str!("../native.sha256");
/// Never fetched: Sunbird uses the copy saved as `native/<sha256>.dll` in its home when its hash
/// matches. Without one it would fetch this URL, which curl rejects as malformed (a bracketed
/// host that is no IPv6 address) before any lookup, proxy or connection.
const URL: &str = "https://[hc-stereo-loader]/hc_stereo_loader_native.dll";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Stereo Loader",
      description = "Sends your microphone in true stereo (2 channels) at a fixed 384 kbit/s. Your microphone device must be set to 2 channels at 48,000 Hz in Windows sound settings, or it stays dual-mono. Join a call after changing it.",
      default = false
   )]
   enabled:          bool,
   #[setting(
      key = "showStereoModeButton",
      title = "Show Stereo Mode button",
      description = "Add a headphones button to the account panel. It switches to the Studio input profile and brings back your previous profile on the next press.",
      default = false
   )]
   show_stereo_mode_button: bool,
   #[setting(
      key = "gainDb",
      title = "Microphone gain (dB)",
      description = "Boosts or cuts your microphone before it is sent, -12 to 30; 0 leaves it as it is.",
      default = 0.0
   )]
   gain:             f64,
   #[setting(
      key = "cbr",
      title = "Constant bit rate",
      description = "Keeps the bit rate steady, which some listeners find clearer for music.",
      default = true
   )]
   cbr:              bool,
   #[setting(
      key = "forceCelt",
      title = "CELT only",
      description = "Encodes with Opus's music mode, which keeps more detail at high bit rates.",
      default = true
   )]
   force_celt:       bool,
   #[setting(
      key = "musicSignal",
      title = "Music signal",
      description = "Tells Opus your microphone carries music rather than speech.",
      default = true
   )]
   music_signal:     bool,
   #[setting(
      key = "fullband",
      title = "Full band",
      description = "Keeps the whole 20 kHz band instead of cutting the top off.",
      default = true
   )]
   fullband:         bool,
   #[setting(
      key = "disableDtx",
      title = "Never cut quiet parts",
      description = "Stops Opus from dropping quiet frames, so the other side hears the room instead of silence gaps.",
      default = true
   )]
   disable_dtx:      bool,
   #[setting(
      key = "complexity",
      title = "Encoder effort",
      description = "How hard Opus works, 0 to 10; 10 keeps the most detail.",
      default = 10.0
   )]
   complexity:       f64,
   #[setting(
      key = "lsbDepth",
      title = "Sample depth",
      description = "How many bits of your microphone Opus keeps, 8 to 24; 24 keeps everything.",
      default = 24.0
   )]
   lsb_depth:        f64,
   #[setting(
      key = "apmStereoGuard",
      title = "Keep left and right apart",
      description = "Restores the stereo image when Discord's echo cancelling or noise suppression collapses it.",
      default = true
   )]
   apm_stereo_guard: bool,
   #[setting(
      key = "rawPcm",
      title = "Lossless microphone (skip Discord's processing)",
      description = "Sends your microphone to Opus exactly as Windows captures it: no low cut, noise suppression, echo cancelling or auto gain. Discord still listens for when you speak. Use headphones, since echo cancelling is skipped too. Join a call after changing it.",
      default = true
   )]
   raw_pcm:          bool,
   #[setting(
      key = "verboseStats",
      title = "Diagnostics log",
      description = "Writes level, stereo and bit rate readings to phoenix_stereo.log every few seconds while you are in a call.",
      default = false
   )]
   verbose_stats:    bool,
}

impl Options {
   fn wanted(&self) -> Wanted {
      Wanted {
         enabled:          self.enabled,
         gain_db:          self.gain,
         cbr:              self.cbr,
         force_celt:       self.force_celt,
         music_signal:     self.music_signal,
         fullband:         self.fullband,
         disable_dtx:      self.disable_dtx,
         complexity:       self.complexity,
         lsb_depth:        self.lsb_depth,
         apm_stereo_guard: self.apm_stereo_guard,
         raw_pcm:          self.raw_pcm,
         verbose_stats:    self.verbose_stats,
         // Always off: the hook's floating overlay window is never shown (see the module docs).
         ui_enabled:       false,
      }
   }
}

thread_local! {
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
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
         write(Level::Warn, &format!("stereo: native library not loaded: {err}"));
         None
      },
   }
}

fn send(id: u32, text: &str) {
   match call(id, "hc_stereo_set", text.as_bytes()) {
      Ok(Some(reply)) if reply == b"ok" => {},
      Ok(reply) => {
         let text = reply.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
         write(Level::Warn, &format!("stereo: settings not taken: {}", text.unwrap_or_default()));
      },
      Err(err) => write(Level::Warn, &format!("stereo: settings not taken: {err}")),
   }
}

async fn apply(options: &Options) {
   // Off, with nothing loaded yet: leave the library out entirely.
   if !options.enabled && LIBRARY.get().is_none() {
      return;
   }
   let Some(id) = library().await else {
      return;
   };
   send(id, &logic::lines(&options.wanted()));
}

struct StereoLoader;

#[sunbird_sdk::plugin(
   platform: "windows",
   settings: Options,
   grants: [native, discord_write],
   description: "Stereo Loader: true stereo microphone audio at up to 384 kbit/s, from 99f9's PhoenixStereo",
   version: "0.2.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for StereoLoader {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      apply(&options).await;
      profile::show(options.show_stereo_mode_button).await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::ShowStereoModeButton) {
         profile::show(settings.show_stereo_mode_button).await;
      } else {
         apply(&settings).await;
      }
   }

   async fn account_switched(_user: u64) {
      profile::account_switched().await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == profile::BUTTON_TAG && matches!(event, Event::Press) {
         profile::press().await;
      }
   }
}
