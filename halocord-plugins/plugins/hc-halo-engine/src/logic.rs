//! What the settings mean for the native library: the `key=value` lines `hc_engine_set` takes
//! (`native/src/config.rs`), HaloAudio's presets and custom bands. No Sunbird calls here, so it
//! tests on the host:
//! `rustc --edition 2024 --test plugins/hc-halo-engine/src/logic.rs --crate-name hc_halo_engine --out-dir target/logic`.

/// HaloAudio's equalizer presets in dB per band: Flat, Bass, Treble, Warm, Podcast, V-Shape,
/// Telephone. Custom (7) reads the typed bands.
pub const PRESETS: [[f32; 16]; 7] = [
   [0.0; 16],
   [4.0, 3.5, 3.0, 2.5, 2.0, 1.5, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
   [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5],
   [2.5, 2.0, 1.5, 0.5, -0.5, -0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.0, 2.0],
   [-2.0, -2.0, -1.5, -1.0, 0.0, 0.5, 1.0, 1.5, 1.5, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
   [3.0, 3.0, 2.5, 1.5, 0.0, -1.0, -1.5, -1.0, 0.0, 1.0, 1.5, 2.0, 2.5, 3.0, 3.0, 3.0],
   [-6.0, -6.0, -4.0, -2.0, 0.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.0, -2.0, -4.0, -6.0, -6.0, -6.0],
];
pub const CUSTOM: usize = 7;

/// Everything the settings page holds, as plain values.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
   /// The voice engine's master switch: off, the library changes nothing.
   pub engine:             bool,
   pub measure:            bool,
   /// kbit/s, 0 for Discord's own.
   pub bitrate_kbps:       u32,
   pub mic_off:            bool,
   pub eq_on:              bool,
   pub preset:             usize,
   pub bands:              String,
   pub q:                  f32,
   /// 0 to 100.
   pub reverb_percent:     f64,
   pub reverb_seconds:     f32,
   pub reverb_tone:        f32,
   pub speaker_off:        bool,
   pub boost_percent:      u32,
   /// -1 to 1.
   pub speaker_pan:        f32,
   pub spam:               bool,
   pub spam_mute:          bool,
   pub spam_threshold:     u32,
   pub spam_sensitivity:   f64,
   pub spam_unmute:        u32,
   pub dynamic:            bool,
   pub dynamic_target:     u32,
   pub dynamic_ratio:      u32,
   pub dynamic_reduce:     u32,
   pub dynamic_raise:      u32,
   pub dynamic_response:   u32,
   pub dynamic_gate:       u32,
   pub force_mono:         bool,
}

/// The bands HaloAudio's text gives: its sixteen `{"f": .., "g": ..}`, or sixteen plain numbers;
/// anything else is flat. Each gain is clamped to ±12 dB and rounded to 0.1 dB.
#[must_use]
pub fn parse_bands(text: &str) -> [f32; 16] {
   let mut bands = [0.0_f32; 16];
   let numbers: Vec<f64> = if text.contains("\"g\"") {
      text
         .split("\"g\"")
         .skip(1)
         .filter_map(|part| leading_number(part.trim_start().strip_prefix(':')?.trim_start()))
         .collect()
   } else {
      text
         .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E'))
         .filter(|part| !part.is_empty())
         .map(str::parse::<f64>)
         .collect::<Result<_, _>>()
         .unwrap_or_default()
   };
   if numbers.len() != bands.len() || numbers.iter().any(|n| !n.is_finite()) {
      return bands;
   }
   for (band, gain) in bands.iter_mut().zip(numbers) {
      #[expect(clippy::cast_possible_truncation, reason = "within ±12")]
      let gain = ((gain.clamp(-12.0, 12.0) * 10.0).round() / 10.0) as f32;
      *band = gain;
   }
   bands
}

fn leading_number(text: &str) -> Option<f64> {
   let end = text
      .char_indices()
      .find(|(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
      .map_or(text.len(), |(at, _)| at);
   text.get(..end)?.parse().ok()
}

/// The equalizer's gains as the settings say, or `None` with it off or flat.
#[must_use]
pub fn bands(wanted: &Wanted) -> Option<[f32; 16]> {
   if !wanted.eq_on {
      return None;
   }
   let gains = if wanted.preset == CUSTOM { parse_bands(&wanted.bands) } else { PRESETS.get(wanted.preset).copied().unwrap_or_default() };
   gains.iter().any(|gain| *gain != 0.0).then_some(gains)
}

fn flag(on: bool) -> &'static str {
   if on { "1" } else { "0" }
}

/// Every key the library takes, so each message sets the whole state. With the engine off, all
/// of it is neutral (Discord's own bit rate, nothing on the microphone or call voices); only the
/// measuring switch stays as set.
#[must_use]
pub fn lines(wanted: &Wanted) -> String {
   let on = wanted.engine;
   let eq = if on { bands(wanted) } else { None };
   let eq = eq.map_or_else(
      || "none".to_owned(),
      |gains| gains.iter().map(f32::to_string).collect::<Vec<_>>().join(","),
   );
   let bitrate = if on { wanted.bitrate_kbps.min(510) * 1000 } else { 0 };
   let reverb = if on { (wanted.reverb_percent / 100.0).clamp(0.0, 1.0) } else { 0.0 };
   [
      format!("measure={}", flag(wanted.measure)),
      format!("bitrate={bitrate}"),
      format!("mic.off={}", flag(on && wanted.mic_off)),
      format!("mic.eq={eq}"),
      format!("mic.q={}", wanted.q),
      format!("mic.reverb={reverb}"),
      format!("mic.size={}", wanted.reverb_seconds),
      format!("mic.tone={}", wanted.reverb_tone),
      format!("voices.boost={}", if on { f64::from(wanted.boost_percent.clamp(100, 1000)) / 100.0 } else { 1.0 }),
      format!("voices.off={}", flag(on && wanted.speaker_off)),
      format!("voices.mono={}", flag(on && wanted.force_mono)),
      format!("voices.pan={}", if on { wanted.speaker_pan } else { 0.0 }),
      format!("spam={}", flag(on && wanted.spam)),
      format!("spam.mute={}", flag(wanted.spam_mute)),
      format!("spam.threshold={}", wanted.spam_threshold),
      format!("spam.sensitivity={}", wanted.spam_sensitivity),
      format!("spam.unmute={}", wanted.spam_unmute),
      format!("dynamic={}", flag(wanted.dynamic)),
      format!("dynamic.target={}", wanted.dynamic_target),
      format!("dynamic.ratio={}", wanted.dynamic_ratio),
      format!("dynamic.reduce={}", wanted.dynamic_reduce),
      format!("dynamic.raise={}", wanted.dynamic_raise),
      format!("dynamic.response={}", wanted.dynamic_response),
      format!("dynamic.gate={}", wanted.dynamic_gate),
   ]
   .join("\n")
}

/// The profile Phoenix's `voice_input_profile` command reports, from its JSON
/// (`{"available":[...],"profile":"custom"}`).
#[must_use]
pub fn profile_of(json: &str) -> Option<String> {
   let after = json.split("\"profile\"").nth(1)?.trim_start().strip_prefix(':')?.trim_start();
   let rest = after.strip_prefix('"')?;
   let name = rest.get(..rest.find('"')?)?;
   (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
   use super::*;

   /// A made-up configuration: the stereo loader at 510, HaloAudio neutral, MicSpamGuard on.
   fn sample() -> Wanted {
      Wanted {
         engine:             true,
         measure:            false,
         bitrate_kbps:       510,
         mic_off:            false,
         eq_on:              false,
         preset:             CUSTOM,
         bands:              String::new(),
         q:                  1.0,
         reverb_percent:     0.0,
         reverb_seconds:     2.0,
         reverb_tone:        7000.0,
         speaker_off:        false,
         boost_percent:      100,
         speaker_pan:        0.0,
         spam:               true,
         spam_mute:          true,
         spam_threshold:     90,
         spam_sensitivity:   5.0,
         spam_unmute:        2,
         dynamic:            true,
         dynamic_target:     50,
         dynamic_ratio:      3,
         dynamic_reduce:     12,
         dynamic_raise:      6,
         dynamic_response:   200,
         dynamic_gate:       40,
         force_mono:         true,
      }
   }

   #[test]
   fn a_sample_makes_these_lines() {
      let text = lines(&sample());
      for line in ["bitrate=510000", "mic.eq=none", "mic.reverb=0", "voices.boost=1", "spam=1", "dynamic=1", "voices.mono=1", "mic.off=0"] {
         assert!(text.lines().any(|l| l == line), "{line} in\n{text}");
      }
      assert!(!text.contains("stereo"), "StereoGuard is gone:\n{text}");
   }

   #[test]
   fn engine_off_is_neutral_everywhere() {
      let text = lines(&Wanted { engine: false, mic_off: true, boost_percent: 1000, measure: true, eq_on: true, preset: 1, ..sample() });
      for line in ["bitrate=0", "mic.off=0", "mic.eq=none", "voices.boost=1", "voices.off=0", "spam=0", "voices.mono=0", "measure=1"] {
         assert!(text.lines().any(|l| l == line), "{line} in\n{text}");
      }
   }

   #[test]
   fn presets_and_custom_bands() {
      let mut wanted = Wanted { eq_on: true, preset: 6, ..sample() };
      assert_eq!(bands(&wanted), Some(PRESETS[6]));
      wanted.preset = 0;
      assert_eq!(bands(&wanted), None, "flat changes nothing");
      wanted.preset = CUSTOM;
      wanted.bands = (0..16).map(|i| format!("{{\"f\":{},\"g\":{}}}", 25 * (i + 1), i - 8)).collect::<Vec<_>>().join(",");
      wanted.bands = format!("[{}]", wanted.bands);
      let gains = bands(&wanted).unwrap();
      assert_eq!((gains[0], gains[15]), (-8.0, 7.0));
      assert_eq!(parse_bands("[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -3.25]")[..2], [12.0, 0.0]);
      assert_eq!(parse_bands("[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -3.25]")[15], -3.3);
      assert_eq!(parse_bands(""), [0.0; 16]);
      assert_eq!(parse_bands("[1, 2]"), [0.0; 16]);
      assert_eq!(parse_bands("rm -rf"), [0.0; 16]);
   }

   #[test]
   fn reads_the_profile() {
      assert_eq!(profile_of(r#"{"available":["voice_isolation","studio","custom"],"profile":"custom"}"#).as_deref(), Some("custom"));
      assert_eq!(profile_of(r#"{"profile": "studio"}"#).as_deref(), Some("studio"));
      assert_eq!(profile_of("null"), None);
      assert_eq!(profile_of(r#"{"profile":"a\"b"}"#), None);
   }
}
