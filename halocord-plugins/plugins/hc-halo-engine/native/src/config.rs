//! The settings the plugin hands the library, as `key=value` lines through `hc_engine_set`. Each
//! message changes only the keys it names, so `measure=1` alone still works. Values are clamped
//! here to what the sound code allows; an unknown key or an unreadable value changes nothing and
//! is answered.

use std::time::Duration;

use crate::{
   dsp::MicFx,
   hearing::{
      Dynamic,
      SpamGuard,
      Voices,
   },
};

/// The highest bit rate Opus takes, in bit/s (the stereo loader's 510 kbit/s).
pub const MOST_BITRATE: i32 = 510_000;
/// The lowest Opus takes.
pub const LEAST_BITRATE: i32 = 6_000;

/// Discord's bit rate request for an encoder at 48 kHz, when what `OPUS_GET_BITRATE` reports can
/// only be an explicit rate. libopus reports `OPUS_AUTO` as `60 * Fs / frame + Fs * channels` and
/// `OPUS_BITRATE_MAX` as a number from the packet limit (above any explicit rate, which it caps at
/// 750 kbit/s a channel), for its last frame size (2.5 ms before the first). A number either of
/// those could be is `None`: it can't be put back exactly, so the encoder is left alone.
#[must_use]
pub fn exact_bitrate(reported: i32, channels: i32) -> Option<i32> {
   const FS: i32 = 48_000;
   const FRAMES: [i32; 9] = [120, 240, 480, 960, 1920, 2880, 3840, 4800, 5760];
   let channels = channels.clamp(1, 2);
   let automatic = FRAMES.iter().any(|frame| 60 * FS / frame + FS * channels == reported);
   let maximum = FRAMES.iter().any(|frame| 1276 * 8 * FS / frame == reported);
   (reported >= 500 && reported <= 750_000 * channels && !automatic && !maximum).then_some(reported)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
   /// Logs the microphone once a second.
   pub measure:     bool,
   /// The microphone encoder's bit rate in bit/s, or 0 for Discord's own.
   pub bitrate:     i32,
   pub mic:         MicFx,
   pub spam_on:     bool,
   pub spam:        SpamGuard,
   pub dynamic_on:  bool,
   pub dynamic:     Dynamic,
   pub boost:       f32,
   pub voices_off:  bool,
   pub mono:        bool,
   pub pan:         f32,
}

impl Default for Config {
   /// Everything neutral: the library changes nothing until the plugin says so.
   fn default() -> Self {
      Self {
         measure:    false,
         bitrate:    0,
         mic:        MicFx::default(),
         spam_on:    false,
         spam:       SpamGuard {
            auto_mute:    true,
            threshold:    99.0,
            sensitivity:  3,
            unmute_after: Some(Duration::from_secs(3)),
            dynamic:      None,
         },
         dynamic_on: false,
         dynamic:    Dynamic {
            target:           55.0,
            ratio:            4.0,
            max_reduction_db: 15.0,
            max_boost_db:     9.0,
            response:         Duration::from_millis(250),
            gate_db:          -42.0,
         },
         boost:      1.0,
         voices_off: false,
         mono:       false,
         pan:        0.0,
      }
   }
}

fn flag(value: &str) -> Result<bool, String> {
   match value {
      "1" | "true" | "on" => Ok(true),
      "0" | "false" | "off" => Ok(false),
      _ => Err(format!("not a switch: {value}")),
   }
}

fn number(value: &str, low: f32, high: f32) -> Result<f32, String> {
   let read = value.parse::<f32>().map_err(|_| format!("not a number: {value}"))?;
   if read.is_finite() { Ok(read.clamp(low, high)) } else { Err(format!("not a number: {value}")) }
}

/// Seconds to let go after, 1 to 3600. Never "stay held": a decoder freed and made again for
/// someone else within moments could carry a hold over, so every hold ends once they're quiet.
fn unmute(value: &str) -> Result<Option<Duration>, String> {
   Ok(Some(Duration::from_secs_f32(number(value, 1.0, 3600.0)?)))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=10")]
fn sensitivity(value: &str) -> Result<u32, String> {
   Ok(number(value, 1.0, 10.0)?.round() as u32)
}

/// Sixteen band gains in dB, comma separated, each clamped to ±12; `none` turns the equalizer off.
fn bands(value: &str) -> Result<Option<[f32; 16]>, String> {
   if value == "none" || value.is_empty() {
      return Ok(None);
   }
   let mut gains = [0.0_f32; 16];
   let mut count = 0;
   for (slot, part) in gains.iter_mut().zip(value.split(',')) {
      *slot = number(part.trim(), -12.0, 12.0)?;
      count += 1;
   }
   if count != 16 || value.split(',').count() != 16 {
      return Err(format!("expected 16 bands, got {}", value.split(',').count()));
   }
   Ok(Some(gains))
}

impl Config {
   /// Applies `key=value` lines (or `;`-separated pairs); all or nothing.
   ///
   /// # Errors
   /// Says which key or value it didn't take; the config is unchanged then.
   pub fn apply(&mut self, text: &str) -> Result<(), String> {
      let mut next = self.clone();
      for pair in text.split(['\n', ';']).map(str::trim).filter(|pair| !pair.is_empty()) {
         let (key, value) = pair.split_once('=').ok_or_else(|| format!("no value: {pair}"))?;
         let (key, value) = (key.trim(), value.trim());
         match key {
            "measure" => next.measure = flag(value)?,
            "bitrate" => {
               #[expect(clippy::cast_possible_truncation, reason = "clamped to Opus's range")]
               let rate = number(value, 0.0, MOST_BITRATE as f32)?.round() as i32;
               next.bitrate = if rate == 0 { 0 } else { rate.max(LEAST_BITRATE) };
            },
            "mic.off" => next.mic.off = flag(value)?,
            "mic.eq" => next.mic.eq = bands(value)?,
            "mic.q" => next.mic.q = number(value, 0.3, 6.0)?,
            "mic.reverb" => next.mic.reverb = number(value, 0.0, 1.0)?,
            "mic.size" => next.mic.reverb_seconds = number(value, 0.2, 6.0)?,
            "mic.tone" => next.mic.reverb_tone = number(value, 1500.0, 16_000.0)?,
            "voices.boost" => next.boost = number(value, 1.0, 10.0)?,
            "voices.off" => next.voices_off = flag(value)?,
            "voices.mono" => next.mono = flag(value)?,
            "voices.pan" => next.pan = number(value, -1.0, 1.0)?,
            "spam" => next.spam_on = flag(value)?,
            "spam.mute" => next.spam.auto_mute = flag(value)?,
            "spam.threshold" => next.spam.threshold = number(value, 50.0, 100.0)?,
            "spam.sensitivity" => next.spam.sensitivity = sensitivity(value)?,
            "spam.unmute" => next.spam.unmute_after = unmute(value)?,
            "dynamic" => next.dynamic_on = flag(value)?,
            "dynamic.target" => next.dynamic.target = number(value, 0.0, 100.0)?,
            "dynamic.ratio" => next.dynamic.ratio = number(value, 1.0, 20.0)?,
            "dynamic.reduce" => next.dynamic.max_reduction_db = number(value, 0.0, 30.0)?,
            "dynamic.raise" => next.dynamic.max_boost_db = number(value, 0.0, 12.0)?,
            "dynamic.response" => next.dynamic.response = Duration::from_secs_f32(number(value, 50.0, 2000.0)? / 1000.0),
            "dynamic.gate" => next.dynamic.gate_db = -number(value, 20.0, 80.0)?,
            _ => return Err(format!("unknown key: {key}")),
         }
      }
      *self = next;
      Ok(())
   }

   /// What call voices go through now.
   #[must_use]
   pub fn voices(&self) -> Voices {
      Voices {
         spam:   self.spam_on.then(|| SpamGuard {
            dynamic: self.dynamic_on.then(|| self.dynamic.clone()),
            ..self.spam.clone()
         }),
         boost:  self.boost,
         off:    self.voices_off,
         mono:   self.mono,
         pan:    self.pan,
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_default_changes_nothing() {
      let config = Config::default();
      assert!(config.voices().neutral());
      assert!(!config.mic.changes());
      assert_eq!(config.bitrate, 0);
   }

   #[test]
   fn keys_change_only_themselves() {
      let mut config = Config::default();
      config.apply("bitrate=510000\nspam=1\ndynamic=1").unwrap();
      config.apply("measure=1").unwrap();
      assert!(config.measure && config.spam_on && config.dynamic_on);
      assert_eq!(config.bitrate, 510_000);
      let voices = config.voices();
      assert_eq!(voices.spam.as_ref().and_then(|spam| spam.dynamic.as_ref()).map(|d| d.gate_db), Some(-42.0));
      config.apply("bitrate=0;dynamic=0").unwrap();
      assert_eq!(config.bitrate, 0);
      assert!(config.voices().spam.unwrap().dynamic.is_none());
   }

   #[test]
   fn values_are_clamped_and_bad_ones_change_nothing() {
      let mut config = Config::default();
      config.apply("bitrate=900000\nvoices.boost=50\nmic.q=0\nbitrate=10").unwrap();
      assert_eq!(config.bitrate, LEAST_BITRATE);
      assert_eq!(config.boost, 10.0);
      assert_eq!(config.mic.q, 0.3);
      let before = config.clone();
      assert!(config.apply("voices.boost=2\nvoices.boost=NaN").is_err());
      assert!(config.apply("spam=maybe").is_err());
      assert!(config.apply("rm=-rf").is_err());
      assert!(config.apply("mic.eq=1,2,3").is_err());
      assert_eq!(config, before, "all or nothing");
      config.apply(&format!("mic.eq={}", ["20"; 16].join(","))).unwrap();
      assert_eq!(config.mic.eq, Some([12.0; 16]));
      config.apply("mic.eq=none").unwrap();
      assert_eq!(config.mic.eq, None);
   }

   #[test]
   fn only_explicit_bit_rates_are_put_back() {
      // Automatic: 20 ms mono 51000, 10 ms 54000, before any frame 72000; stereo 20 ms 99000.
      for (reported, channels) in [(51_000, 1), (54_000, 1), (72_000, 1), (99_000, 2)] {
         assert_eq!(exact_bitrate(reported, channels), None, "{reported}");
      }
      // Maximum: from the packet limit, or past what an explicit rate can be.
      assert_eq!(exact_bitrate(510_400, 1), None);
      assert_eq!(exact_bitrate(1_500_000, 1), None);
      assert_eq!(exact_bitrate(0, 1), None);
      // Discord's explicit rates come back as they are.
      for rate in [8_000, 64_000, 96_000, 128_000, 384_000, 510_000] {
         assert_eq!(exact_bitrate(rate, 1), Some(rate));
      }
   }

   #[test]
   fn halos_guard_values_read_through() {
      let mut config = Config::default();
      config.apply("spam.unmute=0\nvoices.mono=1").unwrap();
      // 0 ("stay held") lets go after a second at least.
      assert_eq!(config.spam.unmute_after, Some(Duration::from_secs(1)));
      assert!(config.voices().mono, "Force Mono reads through");
      assert!(config.apply("stereo=1").is_err(), "StereoGuard is gone");
   }
}
