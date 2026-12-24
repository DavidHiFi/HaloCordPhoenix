//! What Halo's call plugins do with each remote voice, 20 ms at a time, right after its decoder
//! writes it: MicSpamGuard (its dynamic volume, and holding extreme loudness at silence),
//! HaloAudio's boost and off switch for call voices, Force Mono and HaloAudio's speaker pan.
//!
//! Ported as ideas from HaloCord Yapfast's `halocord/hearing.rs`. A voice here is a decoder (one
//! per person in the call); which person it is isn't known yet, so nothing is per person: the
//! guards hold whoever blasts, and the boost is for every voice. The holds are this account's
//! alone, as a local volume is: nobody else hears a difference and nothing goes to Discord. The
//! clock is passed in, so the tests run on made-up time.

use std::{
   collections::HashMap,
   time::Duration,
};

use crate::dsp::voice_out;

/// MicSpamGuard's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SpamGuard {
   /// Holds extreme loudness at silence.
   pub auto_mute:    bool,
   /// The level that counts as extreme, on the meter (0 at -45 dBFS, 100 at full scale).
   pub threshold:    f32,
   /// 1 to 10: higher holds sooner.
   pub sensitivity:  u32,
   /// Quiet this long lets a hold go; `None` keeps it.
   pub unmute_after: Option<Duration>,
   pub dynamic:      Option<Dynamic>,
}

/// MicSpamGuard's dynamic volume: a slow soft-knee compressor toward a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamic {
   /// The level voices are brought toward, on the meter.
   pub target:           f32,
   /// 4 takes 3 dB of every 4 over the target.
   pub ratio:            f32,
   pub max_reduction_db: f32,
   pub max_boost_db:     f32,
   /// How quickly a loud voice is turned down; raising is slower.
   pub response:         Duration,
   /// Quieter than this, in RMS dBFS, isn't speech.
   pub gate_db:          f32,
}

/// Everything set for call voices.
#[derive(Clone, Debug, PartialEq)]
pub struct Voices {
   pub spam:   Option<SpamGuard>,
   /// Every voice times this, 1 to 10 (HaloAudio's output boost).
   pub boost:  f32,
   /// Call voices don't play (HaloAudio's speaker switch).
   pub off:    bool,
   /// Force Mono: both channels of a stereo voice in one.
   pub mono:   bool,
   /// HaloAudio's speaker pan, -1 to 1, for stereo voices.
   pub pan:    f32,
}

impl Default for Voices {
   fn default() -> Self {
      Self {
         spam:   None,
         boost:  1.0,
         off:    false,
         mono:   false,
         pan:    0.0,
      }
   }
}

impl Voices {
   /// Whether call voices go through untouched.
   #[must_use]
   pub fn neutral(&self) -> bool {
      self.spam.is_none() && self.boost == 1.0 && !self.off && !self.mono && self.pan == 0.0
   }
}

/// What a guard did, for the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
   /// The voice's number in the order voices were first heard.
   pub voice: u32,
   pub guard: &'static str,
   pub held:  bool,
}

const METER_FLOOR_DB: f32 = -45.0;
const RAMP: Duration = Duration::from_millis(1500);
const JOIN_GRACE: Duration = Duration::from_secs(1);
const COOLDOWN: Duration = Duration::from_secs(5);
const SPEECH_HOLD: Duration = Duration::from_millis(1500);
const SPEECH_BEFORE_RAISING: Duration = Duration::from_millis(750);
/// Voices not heard this long are forgotten (their decoder is gone).
pub const FORGET: Duration = Duration::from_secs(30);
/// A voice silent this long lets go of its guards' holds: a decoder freed and made again for
/// someone else at the same address never inherits a hold, and quiet counts as quiet.
pub const HOLD_GAP: Duration = Duration::from_secs(2);

/// A guard holding someone at silence, then letting them back over `RAMP`.
#[derive(Clone, Copy, Debug, Default)]
struct Hold {
   quiet_since: Option<Duration>,
   let_go:      Option<Duration>,
}

impl Hold {
   /// Notes a frame; whether the hold is over.
   fn frame(&mut self, now: Duration, quiet: bool, after: Option<Duration>) -> bool {
      if let Some(at) = self.let_go {
         if quiet {
            return now.saturating_sub(at) >= RAMP;
         }
         // Loud again while coming back: back to silence.
         *self = Self::default();
      }
      if !quiet {
         self.quiet_since = None;
         return false;
      }
      let since = *self.quiet_since.get_or_insert(now);
      if after.is_some_and(|after| now.saturating_sub(since) >= after) {
         self.let_go = Some(now);
      }
      false
   }

   fn gain(&self, now: Duration) -> f32 {
      self
         .let_go
         .map_or(0.0, |at| (now.saturating_sub(at).as_secs_f32() / RAMP.as_secs_f32()).min(1.0))
   }
}

#[derive(Clone, Debug)]
struct Voice {
   number:         u32,
   first:          Duration,
   seen:           Duration,
   /// The gain the last frame ended on, so the next one starts there.
   last_gain:      f32,
   loud:           u32,
   spam:           Option<Hold>,
   spam_free_at:   Option<Duration>,
   gain_db:        f32,
   spoke:          Option<Duration>,
   speech:         Duration,
}

impl Voice {
   fn new(number: u32, now: Duration) -> Self {
      Self {
         number,
         first: now,
         seen: now,
         last_gain: 1.0,
         loud: 0,
         spam: None,
         spam_free_at: None,
         gain_db: 0.0,
         spoke: None,
         speech: Duration::ZERO,
      }
   }

   fn guard_gain(&self, now: Duration) -> f32 {
      let hold = |hold: &Option<Hold>| hold.map_or(1.0, |hold| hold.gain(now));
      hold(&self.spam) * 10_f32.powf(self.gain_db / 20.0)
   }
}

/// RMS of interleaved 16-bit samples, in dBFS.
fn decibels(samples: &[i16]) -> f32 {
   if samples.is_empty() {
      return -100.0;
   }
   let sum = samples
      .iter()
      .map(|sample| {
         let value = f64::from(*sample) / 32768.0;
         value * value
      })
      .sum::<f64>();
   #[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "a level")]
   let db = (10.0 * (sum / samples.len() as f64).max(1e-10).log10()) as f32;
   db
}

/// A level on MicSpamGuard's meter, in percent.
fn percent(db: f32) -> f32 {
   ((db - METER_FLOOR_DB) / -METER_FLOOR_DB * 100.0).clamp(0.0, 100.0)
}

/// Every call voice heard lately, keyed by its decoder.
#[derive(Default)]
pub struct Hearing {
   voices:  HashMap<usize, Voice>,
   next:    u32,
   notices: Vec<Notice>,
}

impl Hearing {
   /// Takes new settings: a guard switched off lets its holds go at once.
   pub fn set(&mut self, settings: &Voices) {
      if settings.neutral() {
         // Frames pass untouched from now on, so the next ramp starts from untouched.
         for voice in self.voices.values_mut() {
            voice.last_gain = 1.0;
         }
      }
      let holding = settings.spam.as_ref().is_some_and(|spam| spam.auto_mute);
      let leveling = settings.spam.as_ref().is_some_and(|spam| spam.dynamic.is_some());
      for voice in self.voices.values_mut() {
         if !holding {
            voice.spam = None;
            voice.loud = 0;
         }
         if !leveling {
            voice.gain_db = 0.0;
            voice.spoke = None;
            voice.speech = Duration::ZERO;
         }
      }
   }

   /// One frame of `key`'s voice as its decoder wrote it (`channels` interleaved), changed in
   /// place as `settings` say. `now` is any steady clock.
   pub fn frame(&mut self, settings: &Voices, key: usize, frame: &mut [i16], channels: usize, now: Duration) {
      if settings.neutral() {
         return;
      }
      if !self.voices.contains_key(&key) {
         // A decoder unheard for long is someone else's now: forget the old ones first.
         self.voices.retain(|_, voice| now.saturating_sub(voice.seen) < FORGET);
         self.next = self.next.wrapping_add(1);
      }
      let number = self.next;
      let voice = self.voices.entry(key).or_insert_with(|| Voice::new(number, now));
      let gap = now.saturating_sub(voice.seen);
      if gap >= FORGET {
         // Long gone: whoever this decoder is now starts afresh.
         self.next = self.next.wrapping_add(1);
         *voice = Voice::new(self.next, now);
      } else if gap >= HOLD_GAP {
         voice.spam = None;
         voice.loud = 0;
      }
      voice.seen = now;
      let level = decibels(frame);
      if let Some(spam) = &settings.spam {
         spam_frame(voice, spam, level, now, &mut self.notices);
      }
      let gain = if settings.off {
         0.0
      } else {
         (voice.guard_gain(now) * settings.boost).clamp(0.0, crate::dsp::MOST_GAIN)
      };
      voice_out(frame, channels, voice.last_gain, gain, settings.mono, settings.pan);
      voice.last_gain = gain;
   }

   /// What the guards did since last asked.
   pub fn notices(&mut self) -> Vec<Notice> {
      std::mem::take(&mut self.notices)
   }

   /// How many voices are held at silence now, and how many are known.
   #[must_use]
   pub fn counts(&self) -> (usize, usize) {
      let held = self.voices.values().filter(|voice| voice.spam.is_some()).count();
      (held, self.voices.len())
   }

   #[cfg(test)]
   fn gain_of(&self, key: usize) -> f32 {
      self.voices.get(&key).map_or(1.0, |voice| voice.last_gain)
   }
}

fn spam_frame(voice: &mut Voice, guard: &SpamGuard, level: f32, now: Duration, notices: &mut Vec<Notice>) {
   let loud = percent(level);
   if let Some(hold) = &mut voice.spam {
      if hold.frame(now, loud <= guard.threshold - 10.0, guard.unmute_after) {
         voice.spam = None;
         voice.spam_free_at = Some(now);
         notices.push(Notice { voice: voice.number, guard: "MicSpamGuard", held: false });
      }
      return;
   }
   // Each step of sensitivity under 11 asks for 200 ms more of it.
   let needed = (11 - guard.sensitivity.clamp(1, 10)) * 10;
   let settled = now.saturating_sub(voice.first) >= JOIN_GRACE
      && voice.spam_free_at.is_none_or(|at| now.saturating_sub(at) >= COOLDOWN);
   if guard.auto_mute && settled && loud >= guard.threshold {
      voice.loud += 1;
      if voice.loud >= needed {
         voice.loud = 0;
         voice.spam = Some(Hold::default());
         notices.push(Notice { voice: voice.number, guard: "MicSpamGuard", held: true });
         return;
      }
   } else {
      voice.loud = 0;
   }
   if let Some(dynamic) = &guard.dynamic {
      dynamic_frame(voice, dynamic, level, now);
   }
}

/// The dynamic volume's step for a frame at `level`: MicSpamGuard's soft-knee compressor toward
/// its target, moving the gain smoothly.
fn dynamic_frame(voice: &mut Voice, dynamic: &Dynamic, level: f32, now: Duration) {
   const FRAME: Duration = Duration::from_millis(20);
   const KNEE: f32 = 6.0;
   if level >= dynamic.gate_db {
      if voice.spoke.is_none_or(|at| now.saturating_sub(at) > SPEECH_HOLD) {
         voice.speech = Duration::ZERO;
      }
      voice.spoke = Some(now);
      voice.speech += FRAME;
   }
   let speaking = voice.spoke.is_some_and(|at| now.saturating_sub(at) <= SPEECH_HOLD);
   let wanted = if !speaking {
      0.0
   } else if level < dynamic.gate_db {
      voice.gain_db
   } else {
      let target = METER_FLOOR_DB + dynamic.target * (-METER_FLOOR_DB / 100.0);
      let error = target - level;
      let slope = 1.0 - 1.0 / dynamic.ratio.max(1.0);
      if error < -KNEE / 2.0 {
         error * slope
      } else if error < KNEE / 2.0 {
         -slope * (KNEE / 2.0 - error).powi(2) / (2.0 * KNEE)
      } else if voice.speech >= SPEECH_BEFORE_RAISING {
         (error - KNEE / 2.0) * 0.75
      } else {
         0.0
      }
   }
   .clamp(-dynamic.max_reduction_db.abs(), dynamic.max_boost_db.abs());
   let response = dynamic.response.as_secs_f32().max(0.05);
   let tau = if wanted < voice.gain_db {
      response
   } else if wanted > 0.0 {
      (response * 6.0).max(1.6)
   } else {
      (response * 3.0).max(0.6)
   };
   voice.gain_db += (wanted - voice.gain_db) * (1.0 - (-FRAME.as_secs_f32() / tau).exp());
}

#[cfg(test)]
mod tests {
   use super::*;

   const FRAME: Duration = Duration::from_millis(20);

   fn tone(amplitude: f32, right: f32) -> Vec<i16> {
      #[expect(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "test signal")]
      (0..960)
         .flat_map(|index| {
            let value = (index as f32 * 0.06).sin() * amplitude;
            [value as i16, (value * right) as i16]
         })
         .collect()
   }

   fn blast() -> Vec<i16> {
      (0..1920).map(|index| if index % 40 < 20 { i16::MAX } else { -i16::MAX }).collect()
   }

   struct Call {
      hearing:  Hearing,
      settings: Voices,
      now:      Duration,
   }

   impl Call {
      fn new(settings: Voices) -> Self {
         Self { hearing: Hearing::default(), settings, now: Duration::from_secs(100) }
      }

      /// `frames` frames of `frame` from voice 1, 20 ms apart; the last one as it came out.
      fn feed(&mut self, frame: &[i16], frames: usize) -> Vec<i16> {
         let mut out = frame.to_vec();
         for _ in 0..frames {
            out = frame.to_vec();
            self.hearing.frame(&self.settings, 1, &mut out, 2, self.now);
            self.now += FRAME;
         }
         out
      }

      fn gain(&self) -> f32 {
         self.hearing.gain_of(1)
      }
   }

   fn spam() -> SpamGuard {
      // Halo's: on, extreme at 99, sensitivity 3, let go after 3 s, no dynamic volume here.
      SpamGuard {
         auto_mute:    true,
         threshold:    99.0,
         sensitivity:  3,
         unmute_after: Some(Duration::from_secs(3)),
         dynamic:      None,
      }
   }

   fn halos_dynamic() -> Dynamic {
      Dynamic {
         target:           55.0,
         ratio:            4.0,
         max_reduction_db: 15.0,
         max_boost_db:     9.0,
         response:         Duration::from_millis(250),
         gate_db:          -42.0,
      }
   }

   #[test]
   fn neutral_changes_no_sample() {
      let mut call = Call::new(Voices::default());
      let came = tone(9000.0, 0.3);
      assert_eq!(call.feed(&came, 5), came);
   }

   #[test]
   fn mic_spam_guard_holds_earrape_after_its_threshold_time_and_not_speech() {
      let mut call = Call::new(Voices { spam: Some(spam()), ..Voices::default() });
      call.feed(&tone(8000.0, 1.0), 200);
      assert_eq!(call.gain(), 1.0, "speech is left alone");
      // Sensitivity 3 asks for 80 frames (1.6 s) at 99 or more.
      call.feed(&blast(), 79);
      assert_eq!(call.gain(), 1.0, "not yet");
      let out = call.feed(&blast(), 1);
      assert_eq!(call.gain(), 0.0);
      assert_eq!(out[1919], 0, "the frame that tips it fades to silence");
      assert_eq!(call.hearing.notices(), [Notice { voice: 1, guard: "MicSpamGuard", held: true }]);
      assert_eq!(call.hearing.counts(), (1, 1));
      // Quiet for 3 s lets go over 1.5 s; loud again holds at once.
      call.feed(&tone(100.0, 1.0), 150);
      call.feed(&tone(100.0, 1.0), 10);
      assert!(call.gain() > 0.0 && call.gain() < 0.3, "ramping back: {}", call.gain());
      call.feed(&blast(), 1);
      assert_eq!(call.gain(), 0.0);
      // Switched off, holds let go.
      call.settings.spam = None;
      call.settings.boost = 1.5;
      call.hearing.set(&call.settings);
      call.feed(&tone(100.0, 1.0), 1);
      assert_eq!(call.gain(), 1.5);
   }

   #[test]
   fn a_new_voice_gets_a_second_of_grace() {
      let mut call = Call::new(Voices { spam: Some(SpamGuard { sensitivity: 10, ..spam() }), ..Voices::default() });
      // Sensitivity 10 needs 10 frames, but the first 50 are grace.
      call.feed(&blast(), 49);
      assert_eq!(call.gain(), 1.0);
      call.feed(&blast(), 11);
      assert_eq!(call.gain(), 0.0);
   }

   #[test]
   fn dynamic_volume_turns_loud_down_and_quiet_up_within_its_limits() {
      let settings = Voices { spam: Some(SpamGuard { auto_mute: false, dynamic: Some(halos_dynamic()), ..spam() }), ..Voices::default() };
      let mut call = Call::new(settings.clone());
      // -6 dBFS RMS is far over the target (about -20 dBFS).
      call.feed(&tone(16384.0 * 1.41, 1.0), 250);
      let down = 20.0 * call.gain().log10();
      assert!((-15.01..-6.0).contains(&down), "{down}");
      // -35 dBFS comes up, by at most 9 dB.
      let mut call = Call::new(settings);
      call.feed(&tone(820.0, 1.0), 1000);
      let up = 20.0 * call.gain().log10();
      assert!((3.0..=9.01).contains(&up), "{up}");
   }

   #[test]
   fn boost_and_off_for_every_voice_clamped_at_1000_percent() {
      let mut call = Call::new(Voices { boost: 10.0, spam: Some(SpamGuard { auto_mute: false, dynamic: Some(Dynamic { max_boost_db: 12.0, ..halos_dynamic() }), ..spam() }), ..Voices::default() });
      call.feed(&tone(400.0, 1.0), 2000);
      assert!(call.gain() <= 10.0, "{}", call.gain());
      let mut call = Call::new(Voices { off: true, ..Voices::default() });
      call.feed(&tone(8000.0, 1.0), 1);
      assert!(call.feed(&tone(8000.0, 1.0), 1).iter().all(|s| *s == 0));
   }

   #[test]
   fn switching_off_a_part_of_mic_spam_guard_ends_what_it_did() {
      let leveling = Voices {
         spam: Some(SpamGuard { auto_mute: false, dynamic: Some(halos_dynamic()), ..spam() }),
         ..Voices::default()
      };
      let mut call = Call::new(leveling);
      call.feed(&tone(16384.0 * 1.41, 1.0), 250);
      assert!(call.gain() < 0.5);
      // Dynamic volume off, MicSpamGuard still on: the voice is at its own level again.
      call.settings.spam = Some(SpamGuard { auto_mute: false, ..spam() });
      call.hearing.set(&call.settings);
      call.feed(&tone(16384.0 * 1.41, 1.0), 1);
      assert_eq!(call.gain(), 1.0);
      // A hold that never lets go ends when "hold extreme loudness" is switched off.
      let mut call = Call::new(Voices {
         spam: Some(SpamGuard { sensitivity: 10, unmute_after: None, ..spam() }),
         ..Voices::default()
      });
      call.feed(&blast(), 70);
      assert_eq!(call.gain(), 0.0);
      call.settings.spam = Some(SpamGuard { auto_mute: false, unmute_after: None, ..spam() });
      call.hearing.set(&call.settings);
      call.feed(&blast(), 1);
      assert_eq!(call.gain(), 1.0);
   }

   #[test]
   fn a_ramp_after_neutral_starts_from_untouched() {
      let mut call = Call::new(Voices { boost: 10.0, ..Voices::default() });
      call.feed(&tone(100.0, 1.0), 3);
      assert_eq!(call.gain(), 10.0);
      call.settings = Voices::default();
      call.hearing.set(&call.settings);
      call.settings = Voices { mono: true, ..Voices::default() };
      call.hearing.set(&call.settings);
      let came = tone(1000.0, 1.0);
      assert_eq!(call.feed(&came, 1), came, "no leftover boost");
   }

   #[test]
   fn a_decoder_back_after_a_gap_inherits_no_hold() {
      let mut call = Call::new(Voices {
         spam: Some(SpamGuard { sensitivity: 10, unmute_after: None, ..spam() }),
         ..Voices::default()
      });
      call.feed(&blast(), 70);
      assert_eq!(call.gain(), 0.0);
      // 88 s later the same address speaks quietly: it is heard.
      call.now += Duration::from_secs(88);
      let out = call.feed(&tone(1000.0, 1.0), 1);
      assert_eq!(call.gain(), 1.0);
      assert!(out.iter().any(|s| *s != 0));
      // After a 2 s gap a held voice is let go as well.
      call.feed(&blast(), 120);
      assert_eq!(call.gain(), 0.0);
      call.now += HOLD_GAP;
      call.feed(&tone(1000.0, 1.0), 1);
      assert_eq!(call.gain(), 1.0);
   }

   #[test]
   fn voices_are_kept_apart_and_old_ones_forgotten() {
      let settings = Voices { spam: Some(SpamGuard { sensitivity: 10, ..spam() }), ..Voices::default() };
      let mut hearing = Hearing::default();
      let mut now = Duration::from_secs(10);
      for _ in 0..200 {
         let mut loud = blast();
         let mut calm = tone(3000.0, 1.0);
         hearing.frame(&settings, 1, &mut loud, 2, now);
         hearing.frame(&settings, 2, &mut calm, 2, now);
         now += FRAME;
      }
      assert_eq!(hearing.gain_of(1), 0.0);
      assert_eq!(hearing.gain_of(2), 1.0);
      // 30 s later a new decoder appears: both old ones go.
      let mut calm = tone(3000.0, 1.0);
      hearing.frame(&settings, 3, &mut calm, 2, now + FORGET);
      assert_eq!(hearing.counts(), (0, 1));
   }
}
