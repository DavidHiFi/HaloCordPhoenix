//! The guard itself, free of Discord: samples and volumes go in, volume
//! changes and notices come out.

use std::collections::BTreeMap;

/// A reading this old no longer counts.
const STALE_MS: u64 = 3000;
const TRIGGER_COOLDOWN_MS: u64 = 3000;
/// The meter's zero: -45 dB reads 0%, 0 dB reads 100%.
const FLOOR_DB: f64 = -45.0;
const SPEECH_HOLD_MS: u64 = 1500;
/// Quieter than this is background noise, not a voice.
const GATE_DB: f64 = -48.0;
const RATIO: f64 = 2.0;
const KNEE_DB: f64 = 6.0;
const CEILING: f64 = 200.0;
const DEADBAND: f64 = 0.05;
const RECOVER_MS: f64 = 1500.0;
/// Discord's volume slider is not linear: the loudness is the slider to this power.
const CURVE: f64 = 2.8;

/// A slider percent as linear loudness, 100 for both at full.
#[must_use]
pub fn amplitude(percent: f64) -> f64 {
   100.0 * (percent.max(0.0) / 100.0).powf(CURVE)
}

/// Linear loudness back as a slider percent.
#[must_use]
pub fn slider(amplitude: f64) -> u32 {
   let percent = 100.0 * (amplitude.max(0.0) / 100.0).powf(1.0 / CURVE);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=200")]
   let percent = percent.round().clamp(0.0, CEILING) as u32;
   percent
}

/// A level in dB as the meter's percent.
#[must_use]
pub fn meter(db: f64) -> u32 {
   if !db.is_finite() {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=100")]
   let percent = ((db.min(0.0) - FLOOR_DB) / -FLOOR_DB * 100.0).round().clamp(0.0, 100.0) as u32;
   percent
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
   pub auto_mute:      bool,
   pub threshold:      u32,
   /// Extreme samples in a row before a mute.
   pub needed:         u32,
   /// 0 leaves people muted until restored by hand.
   pub unmute_ms:      u64,
   pub dynamic:        bool,
   pub target:         f64,
   pub max_reduction:  f64,
   pub max_boost:      f64,
   pub response:       f64,
}

/// How many extreme samples in a row a sensitivity from 1 to 10 asks for.
#[must_use]
pub fn needed(sensitivity: f64) -> u32 {
   let sensitivity = if sensitivity.is_finite() { sensitivity.clamp(1.0, 10.0) } else { 5.0 };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "between 0 and 4")]
   let count = ((11.0 - sensitivity) * 0.4).round() as u32;
   count.max(1)
}

/// A number the owner typed, held to the range the original's slider had.
#[must_use]
pub fn within(value: f64, low: f64, high: f64, default: f64) -> f64 {
   if value.is_finite() { value.clamp(low, high) } else { default }
}

/// One thing to tell the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
   Muted { level: u32 },
   /// Back to 100% by itself.
   Recovered,
   /// Unmuted by hand.
   Unmuted,
   Balanced { percent: u32, down: bool },
   /// Balancing ended, at this volume.
   Restored { percent: u32, by_hand: bool },
}

impl Note {
   /// Whether only the detailed notices show it.
   #[must_use]
   pub const fn detailed(&self) -> bool {
      matches!(self, Self::Balanced { .. } | Self::Restored { by_hand: false, .. })
   }

   #[must_use]
   pub fn text(&self, name: &str, verbose: bool, unmute_ms: u64) -> String {
      let (main, more) = match self {
         Self::Muted { level } => (
            format!("Muted {name} for extreme loudness."),
            Some(format!(
               "Level {level}%. {}",
               if unmute_ms > 0 {
                  "Volume will return to 100% after the quiet interval."
               } else {
                  "Auto restore is off; restore manually."
               }
            )),
         ),
         Self::Recovered => (
            format!("Restored {name} to 100%."),
            Some(format!("After {} without loud audio.", duration(unmute_ms / 1000))),
         ),
         Self::Unmuted => (format!("Unmuted {name}."), None),
         Self::Balanced { percent, down } => (
            format!("{} {name} to {percent}%.", if *down { "Turned down" } else { "Raised" }),
            Some("Balancing their incoming voice level.".to_owned()),
         ),
         Self::Restored { percent, .. } => (
            format!("Restored {name} to {percent}%."),
            Some("Automatic balancing ended after quiet audio.".to_owned()),
         ),
      };
      match more {
         Some(more) if verbose => format!("{main} {more}"),
         _ => main,
      }
   }
}

fn duration(seconds: u64) -> String {
   let (count, unit) = if seconds >= 60 && seconds.is_multiple_of(60) { (seconds / 60, "minute") } else { (seconds, "second") };
   format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// What one step asks for: a volume to set, in slider percent, and a notice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
   pub volume: Option<u32>,
   pub note:   Option<Note>,
}

/// Someone held silent, until quiet long enough to fade back in.
#[derive(Clone, Debug)]
struct Hold {
   /// The slider before the mute, for a restore by hand.
   base:       u32,
   applied:    u32,
   quiet:      Option<u64>,
   ticked:     u64,
   recovering: bool,
   loudness:   f64,
}

impl Hold {
   const fn new(base: u32, now: u64) -> Self {
      Self { base, applied: 0, quiet: Some(now), ticked: now, recovering: false, loudness: 0.0 }
   }

   /// A fresh reading. A loud one starts the quiet wait over.
   const fn observe(&mut self, safe: bool, at: u64) {
      if !safe {
         self.quiet = None;
         self.recovering = false;
         self.loudness = 0.0;
      } else if self.quiet.is_none() {
         self.quiet = Some(at);
      }
   }

   /// The slider to show now, and whether the fade is over.
   fn tick(&mut self, now: u64, heard: u64, wait: u64) -> (u32, bool) {
      #[expect(clippy::cast_precision_loss, reason = "at most 250")]
      let dt = now.saturating_sub(self.ticked).min(250) as f64;
      self.ticked = now;
      // Nothing heard for two seconds is quiet too.
      if self.quiet.is_none() && now.saturating_sub(heard) > 2000 {
         self.quiet = Some(heard + 2000);
      }
      if wait == 0 || self.quiet.is_none_or(|since| now.saturating_sub(since) < wait) {
         return (0, false);
      }
      if !self.recovering {
         self.recovering = true;
         return (0, false);
      }
      self.loudness = (self.loudness + 100.0 * dt / RECOVER_MS).min(100.0);
      (slider(self.loudness), self.loudness >= 100.0 - 0.00001)
   }
}

/// Someone whose volume is being evened out.
#[derive(Clone, Debug)]
struct Balance {
   base:     u32,
   applied:  u32,
   at:       u64,
   gain:     f64,
   input:    f64,
   sampled:  u64,
   spoke:    u64,
   speech:   u64,
   noticed:  Option<(u64, bool, u32)>,
}

impl Balance {
   const fn new(base: u32, input: f64, now: u64) -> Self {
      Self { base, applied: base, at: now, gain: 0.0, input, sampled: now, spoke: now, speech: 0, noticed: None }
   }

   fn hear(&mut self, db: f64, now: u64) {
      let dt = now.saturating_sub(self.sampled).min(STALE_MS);
      if db >= GATE_DB {
         self.speech = if now.saturating_sub(self.spoke) < STALE_MS { self.speech + dt } else { 0 };
         #[expect(clippy::cast_precision_loss, reason = "at most 3000")]
         let alpha = 1.0 - (-(dt as f64) / if db > self.input { 75.0 } else { 200.0 }).exp();
         self.input += (db - self.input) * alpha;
         self.spoke = now;
      }
      self.sampled = now;
   }

   /// The least and most gain allowed from this base, in dB.
   fn limits(&self, config: &Config) -> (f64, f64) {
      let base = amplitude(f64::from(self.base));
      let floor = base.min(amplitude(5.0));
      let least = (20.0 * (floor / base).log10()).max(-config.max_reduction);
      let most = (20.0 * (base.max(amplitude(CEILING)) / base).log10()).min(config.max_boost);
      (least, most)
   }

   fn wanted(&self, config: &Config, now: u64) -> f64 {
      if now.saturating_sub(self.spoke) > SPEECH_HOLD_MS || now.saturating_sub(self.sampled) >= STALE_MS {
         return 0.0;
      }
      let target = FLOOR_DB + config.target * (-FLOOR_DB / 100.0);
      let output = self.input + 20.0 * (amplitude(f64::from(self.base)) / 100.0).log10();
      let error = target - output;
      let gain = if error < -KNEE_DB / 2.0 {
         error * (1.0 - 1.0 / RATIO)
      } else if error < KNEE_DB / 2.0 {
         -(1.0 - 1.0 / RATIO) * (KNEE_DB / 2.0 - error).powi(2) / (2.0 * KNEE_DB)
      } else if self.speech >= 750 {
         (error - KNEE_DB / 2.0) * 0.75
      } else {
         0.0
      };
      let (least, most) = self.limits(config);
      gain.min(most).max(least)
   }

   /// Moves the gain toward what is wanted. True once they went quiet and the volume is back.
   fn tick(&mut self, config: &Config, now: u64) -> (Step, bool) {
      let target = self.wanted(config, now);
      #[expect(clippy::cast_precision_loss, reason = "at most 1000")]
      let dt = now.saturating_sub(self.at).min(1000) as f64;
      let tau = if target < 0.0 && target < self.gain {
         config.response
      } else if target > self.gain && target > 0.0 {
         (config.response * 6.0).max(1600.0)
      } else {
         (config.response * 3.0).max(600.0)
      };
      self.gain += (target - self.gain) * (1.0 - (-dt / tau).exp());
      let (least, most) = self.limits(config);
      self.gain = self.gain.min(most).max(least);
      self.at = now;
      let mut step = Step::default();
      let wanted = amplitude(f64::from(self.base)) * 10f64.powf(self.gain / 20.0);
      let shown = amplitude(f64::from(self.applied));
      let percent = slider(wanted);
      if percent != self.applied && (wanted - shown).abs() >= (shown * DEADBAND).max(0.5) {
         self.applied = percent;
         step.volume = Some(percent);
         let down = percent < self.base;
         let due = match self.noticed {
            Some((at, was, volume)) => {
               now.saturating_sub(at) >= 10_000 && (was != down || percent.abs_diff(volume) >= 20)
            },
            None => true,
         };
         if percent.abs_diff(self.base) > 5 && due {
            step.note = Some(Note::Balanced { percent, down });
            self.noticed = Some((now, down, percent));
         }
      }
      (step, now.saturating_sub(self.spoke) > SPEECH_HOLD_MS && self.gain.abs() < 0.05)
   }
}

#[derive(Clone, Debug, Default)]
struct Person {
   level:     u32,
   heard:     u64,
   /// Extreme samples in a row, and the last one's time.
   loud:      (u32, u64),
   triggered: Option<u64>,
   hold:      Option<Hold>,
   balance:   Option<Balance>,
   /// Restored by hand: left alone until Resume.
   paused:    bool,
}

/// How one person stands, for the levels window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
   pub user:    u64,
   pub level:   u32,
   pub muted:   bool,
   /// The volume balancing set.
   pub turned:  Option<u32>,
   pub paused:  bool,
}

#[derive(Default)]
pub struct Guard {
   people: BTreeMap<u64, Person>,
}

impl Guard {
   /// Notes a reading taken at `at`, and returns whether it is a new one.
   pub fn hear(&mut self, user: u64, db: f64, at: u64, now: u64) -> bool {
      let person = self.people.entry(user).or_default();
      // The same reading comes again until the voice engine takes the next one.
      if at <= person.heard.saturating_add(50) {
         if now.saturating_sub(person.heard) >= STALE_MS {
            person.level = 0;
         }
         return false;
      }
      person.heard = at;
      person.level = meter(db);
      true
   }

   /// Whether the next step reads this person's volume: only someone loud, held or being
   /// balanced, so a quiet call costs nothing.
   #[must_use]
   pub fn busy(&self, user: u64, db: f64, config: &Config) -> bool {
      self.people.get(&user).is_some_and(|person| {
         person.hold.is_some()
            || person.balance.is_some()
            || (config.auto_mute && person.level >= config.threshold)
            || (config.dynamic && !person.paused && db >= GATE_DB)
      })
   }

   /// Forgets the run of loud samples when one was not loud.
   pub fn calm(&mut self, user: u64) {
      if let Some(person) = self.people.get_mut(&user) {
         person.loud = (0, 0);
      }
   }

   /// One look at `user`, whose slider reads `volume`. `fresh` carries a new reading's level.
   pub fn step(&mut self, user: u64, fresh: Option<f64>, volume: u32, now: u64, config: &Config) -> Step {
      let person = self.people.entry(user).or_default();
      let level = person.level;
      if let Some(hold) = &mut person.hold {
         // They moved the slider themselves, so their choice stands.
         if volume.abs_diff(hold.applied) > 1 {
            person.hold = None;
            return Step::default();
         }
         if fresh.is_some() {
            hold.observe(level + 10 <= config.threshold, now);
         }
         let (percent, done) = hold.tick(now, person.heard, config.unmute_ms);
         if done {
            person.hold = None;
            return Step { volume: Some(100), note: Some(Note::Recovered) };
         }
         if percent == hold.applied {
            return Step::default();
         }
         hold.applied = percent;
         return Step { volume: Some(percent), note: None };
      }
      if let Some(db) = fresh {
         if config.auto_mute && level >= config.threshold && volume > 0 {
            let (count, last) = person.loud;
            let count = if count > 0 && now.saturating_sub(last) >= STALE_MS { 1 } else { count + 1 };
            person.loud = (count, now);
            if count >= config.needed
               && person.triggered.is_none_or(|at| now.saturating_sub(at) > TRIGGER_COOLDOWN_MS)
            {
               let base = person.balance.take().map_or(volume, |balance| balance.base);
               person.loud = (0, 0);
               person.triggered = Some(now);
               person.hold = Some(Hold::new(base, now));
               return Step { volume: Some(0), note: Some(Note::Muted { level }) };
            }
         } else {
            person.loud = (0, 0);
         }
         if config.dynamic && !person.paused {
            match &mut person.balance {
               Some(balance) => balance.hear(db, now),
               None if db >= GATE_DB && volume > 0 => person.balance = Some(Balance::new(volume, db, now)),
               None => {},
            }
         }
      }
      let Some(balance) = &mut person.balance else {
         return Step::default();
      };
      if volume.abs_diff(balance.applied) > 1 {
         if volume == 0 {
            person.balance = None;
            return Step::default();
         }
         balance.base = volume;
         balance.applied = volume;
         balance.gain = 0.0;
         balance.at = now;
         return Step::default();
      }
      let (step, done) = balance.tick(config, now);
      if done {
         let percent = balance.base;
         let moved = balance.applied != percent;
         person.balance = None;
         return Step {
            volume: moved.then_some(percent),
            note:   moved.then_some(Note::Restored { percent, by_hand: false }),
         };
      }
      step
   }

   /// Ends a mute, giving the volume to put back.
   pub fn unmute(&mut self, user: u64) -> Option<u32> {
      self.people.get_mut(&user)?.hold.take().map(|hold| hold.base)
   }

   /// Ends balancing, giving the volume to put back. By hand, it stays off until `resume`.
   pub fn restore(&mut self, user: u64, by_hand: bool) -> Option<u32> {
      let person = self.people.get_mut(&user)?;
      let balance = person.balance.take()?;
      person.paused |= by_hand;
      Some(balance.base)
   }

   pub fn resume(&mut self, user: u64) {
      if let Some(person) = self.people.get_mut(&user) {
         person.paused = false;
      }
   }

   pub fn resume_all(&mut self) {
      for person in self.people.values_mut() {
         person.paused = false;
      }
   }

   /// Drops everyone not in `here`, giving back the volumes of those still held.
   pub fn keep(&mut self, here: &[u64]) -> Vec<(u64, u32)> {
      let held = self.held().into_iter().filter(|(user, _)| !here.contains(user)).collect();
      self.people.retain(|user, _| here.contains(user));
      held
   }

   /// Everyone muted, and everyone being balanced.
   #[must_use]
   pub fn muted(&self) -> Vec<u64> {
      self.people.iter().filter(|(_, person)| person.hold.is_some()).map(|(user, _)| *user).collect()
   }

   #[must_use]
   pub fn balanced(&self) -> Vec<u64> {
      self.people.iter().filter(|(_, person)| person.balance.is_some()).map(|(user, _)| *user).collect()
   }

   /// Whose volume is not their own right now, with the volume to put back.
   #[must_use]
   pub fn held(&self) -> Vec<(u64, u32)> {
      self
         .people
         .iter()
         .filter_map(|(user, person)| {
            let base = person.hold.as_ref().map(|hold| hold.base);
            Some((*user, base.or_else(|| {
               person.balance.as_ref().filter(|balance| balance.applied != balance.base).map(|balance| balance.base)
            })?))
         })
         .collect()
   }

   #[must_use]
   pub fn standings(&self) -> Vec<Standing> {
      self
         .people
         .iter()
         .map(|(user, person)| Standing {
            user:   *user,
            level:  person.level,
            muted:  person.hold.is_some(),
            turned: person.balance.as_ref().map(|balance| balance.applied).filter(|_| person.hold.is_none()),
            paused: person.paused,
         })
         .collect()
   }
}

/// Volumes to put back, as `user:percent` pairs for storage.
#[must_use]
pub fn encode(held: &[(u64, u32)]) -> String {
   let pairs: Vec<String> = held.iter().map(|(user, volume)| format!("{user}:{volume}")).collect();
   format!("\"{}\"", pairs.join(","))
}

#[must_use]
pub fn decode(text: &str) -> Vec<(u64, u32)> {
   text
      .trim_matches('"')
      .split(',')
      .filter_map(|pair| {
         let (user, volume) = pair.split_once(':')?;
         Some((user.parse().ok()?, volume.parse().ok().filter(|volume| *volume <= 200)?))
      })
      .collect()
}

#[must_use]
pub fn encode_ids(ids: &[u64]) -> String {
   let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
   format!("\"{}\"", ids.join(","))
}

#[must_use]
pub fn decode_ids(text: &str) -> Vec<u64> {
   text.trim_matches('"').split(',').filter_map(|id| id.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn config() -> Config {
      Config {
         auto_mute:     true,
         threshold:     98,
         needed:        2,
         unmute_ms:     10_000,
         dynamic:       false,
         target:        65.0,
         max_reduction: 12.0,
         max_boost:     6.0,
         response:      250.0,
      }
   }

   /// Runs one reading a second and a look every 200 ms, the way the voice engine does, and
   /// returns the notes and the final slider.
   fn run(guard: &mut Guard, config: &Config, from: u64, seconds: u64, db: f64, volume: &mut u32) -> Vec<Note> {
      let mut notes = Vec::new();
      for tick in 0..seconds * 5 {
         let now = from + tick * 200;
         let at = from + tick / 5 * 1000;
         let fresh = guard.hear(1, db, at, now).then_some(db);
         if fresh.is_some() || guard.busy(1, db, config) {
            let step = guard.step(1, fresh, *volume, now, config);
            if let Some(next) = step.volume {
               *volume = next;
            }
            notes.extend(step.note);
         }
      }
      notes
   }

   #[test]
   fn the_meter_runs_from_minus_45_to_0_db() {
      assert_eq!((meter(0.0), meter(-45.0), meter(-100.0), meter(-22.5)), (100, 0, 0, 50));
   }

   #[test]
   fn the_slider_curve_goes_both_ways() {
      for percent in [0u32, 5, 50, 100, 150, 200] {
         assert_eq!(slider(amplitude(f64::from(percent))), percent);
      }
   }

   #[test]
   fn sensitivity_sets_how_many_loud_samples_mute() {
      assert_eq!((needed(1.0), needed(3.0), needed(5.0), needed(10.0)), (4, 3, 2, 1));
   }

   #[test]
   fn extreme_loudness_mutes_then_fades_back_to_full() {
      let mut guard = Guard::default();
      let mut volume = 80;
      let notes = run(&mut guard, &config(), 10_000, 3, 0.0, &mut volume);
      assert_eq!(notes, [Note::Muted { level: 100 }]);
      assert_eq!(volume, 0);
      let notes = run(&mut guard, &config(), 13_000, 9, -60.0, &mut volume);
      assert!(notes.is_empty(), "{notes:?}");
      assert_eq!(volume, 0);
      let notes = run(&mut guard, &config(), 22_000, 6, -60.0, &mut volume);
      assert_eq!(notes, [Note::Recovered]);
      assert_eq!(volume, 100);
   }

   #[test]
   fn no_auto_unmute_keeps_them_silent() {
      let config = Config { unmute_ms: 0, ..config() };
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config, 10_000, 3, 0.0, &mut volume);
      run(&mut guard, &config, 13_000, 60, -60.0, &mut volume);
      assert_eq!(volume, 0);
      assert_eq!(guard.unmute(1), Some(100));
   }

   #[test]
   fn one_loud_sample_is_not_enough() {
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config(), 10_000, 1, 0.0, &mut volume);
      run(&mut guard, &config(), 11_000, 1, -20.0, &mut volume);
      run(&mut guard, &config(), 12_000, 1, 0.0, &mut volume);
      assert_eq!(volume, 100);
   }

   #[test]
   fn a_slider_moved_by_hand_wins() {
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config(), 10_000, 3, 0.0, &mut volume);
      volume = 60;
      run(&mut guard, &config(), 13_000, 20, -60.0, &mut volume);
      assert_eq!(volume, 60);
      assert!(guard.muted().is_empty());
   }

   #[test]
   fn loud_voices_come_down_and_come_back_after_silence() {
      let config = Config { dynamic: true, auto_mute: false, ..config() };
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config, 10_000, 10, -3.0, &mut volume);
      assert!((50..90).contains(&volume), "{volume}");
      run(&mut guard, &config, 20_000, 15, -100.0, &mut volume);
      assert_eq!(volume, 100);
      assert!(guard.balanced().is_empty());
   }

   #[test]
   fn quiet_voices_go_up_within_the_boost_limit() {
      let config = Config { dynamic: true, ..config() };
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config, 10_000, 30, -40.0, &mut volume);
      let most = slider(100.0 * 10f64.powf(6.0 / 20.0));
      assert!(volume > 110 && volume <= most, "{volume}");
   }

   #[test]
   fn restoring_by_hand_pauses_balancing_until_resume() {
      let config = Config { dynamic: true, auto_mute: false, ..config() };
      let mut guard = Guard::default();
      let mut volume = 100;
      run(&mut guard, &config, 10_000, 10, -3.0, &mut volume);
      volume = guard.restore(1, true).unwrap_or_default();
      assert_eq!(volume, 100);
      run(&mut guard, &config, 20_000, 10, -3.0, &mut volume);
      assert_eq!(volume, 100);
      guard.resume(1);
      run(&mut guard, &config, 30_000, 10, -3.0, &mut volume);
      assert!(volume < 90, "{volume}");
   }

   #[test]
   fn people_who_leave_get_their_volume_back() {
      let mut guard = Guard::default();
      let mut volume = 70;
      run(&mut guard, &config(), 10_000, 3, 0.0, &mut volume);
      assert_eq!(guard.held(), [(1, 70)]);
      assert_eq!(guard.keep(&[2]), [(1, 70)]);
      assert!(guard.held().is_empty());
   }

   #[test]
   fn notices_read_like_the_original() {
      assert_eq!(Note::Muted { level: 99 }.text("Ann", false, 3000), "Muted Ann for extreme loudness.");
      assert_eq!(
         Note::Recovered.text("Ann", true, 60_000),
         "Restored Ann to 100%. After 1 minute without loud audio."
      );
      assert_eq!(Note::Balanced { percent: 60, down: true }.text("Ann", false, 0), "Turned down Ann to 60%.");
   }

   #[test]
   fn storage_survives_a_round_trip() {
      let held = [(5, 70), (9, 100)];
      assert_eq!(decode(&encode(&held)), held);
      assert_eq!(decode("\"\""), []);
      assert_eq!(decode("\"5:900,x:1\""), []);
      assert_eq!(decode_ids(&encode_ids(&[3, 4])), [3, 4]);
   }
}
