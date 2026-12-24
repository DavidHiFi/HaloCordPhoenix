//! How stereo each person is, when that silences them, and how their volume comes back.
//!
//! All times are the native library's own clock, in milliseconds.

use std::collections::{
   HashMap,
   VecDeque,
};

/// The original looks at everyone this often; decays below are for one look.
const LOOK_MS: u64 = 50;
const PAN_WINDOW_MS: u64 = 4000;
const TRIGGER_COOLDOWN_MS: u64 = 3000;
const REMUTE_COOLDOWN_MS: u64 = 5000;
const JOIN_GRACE_MS: u64 = 1000;
/// Quieter than this, both channels added, is no sound.
const NOISE_GATE: f64 = 0.01;
const RELEASE: f64 = 0.3;
const EVIDENCE_DECAY: f64 = 0.96;
/// How far under the threshold counts as mono again.
const RELEASE_MARGIN_DB: f64 = 6.0;
/// No sound for this long is silence.
const SILENT_MS: u64 = 150;
/// The library keeps about this much, so a longer gap between looks says nothing.
const KNOWN_MS: u64 = 1500;
/// Without word for this long, the quiet time starts over.
const MAX_GAP_MS: u64 = 200;
const RECOVERY_MS: f64 = 1500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
   /// In dB. 0 is full stereo.
   pub threshold: f64,
   /// How many looks over the threshold silence someone.
   pub needed:    f64,
   /// 0 never brings anyone back by itself.
   pub unmute_ms: u64,
}

#[must_use]
pub fn threshold(value: f64) -> f64 {
   if !value.is_finite() || value > 0.0 { -22.0 } else { value.clamp(-40.0, -4.0) }
}

#[must_use]
pub fn needed(sensitivity: f64) -> f64 {
   let sensitivity = if sensitivity.is_finite() { sensitivity.clamp(1.0, 10.0) } else { 7.0 };
   (11.0 - sensitivity.round()).max(1.0)
}

#[must_use]
pub fn to_db(score: f64) -> f64 {
   if score <= 0.0 { -60.0 } else { (20.0 * score.log10()).max(-60.0) }
}

/// One short stretch of someone's sound: the loudness of each channel, of their middle and of
/// their difference, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
   pub at:    u64,
   pub left:  f64,
   pub right: f64,
   pub mid:   f64,
   pub side:  f64,
}

/// One stream's readings. One of `ids` is its SSRC.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
   pub user:     u64,
   pub ids:      [u32; 2],
   pub readings: Vec<Reading>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
   pub on:    bool,
   pub now:   u64,
   pub heard: Vec<Heard>,
}

fn reading(text: &str) -> Option<Reading> {
   let mut parts = text.split(',');
   let at = parts.next()?.parse().ok()?;
   let mut level = || Some(f64::from(parts.next()?.parse::<u32>().ok()?) / 100_000.0);
   Some(Reading { at, left: level()?, right: level()?, mid: level()?, side: level()? })
}

fn heard(line: &str) -> Option<Heard> {
   let mut words = line.split(' ');
   let user = words.next()?.parse().ok()?;
   let ids = [words.next()?.parse().ok()?, words.next()?.parse().ok()?];
   Some(Heard { user, ids, readings: words.filter_map(reading).collect() })
}

/// Reads what `hc_voice_levels` replied.
#[must_use]
pub fn parse(text: &str) -> Option<Report> {
   let mut lines = text.lines();
   let mut head = lines.next()?.split(' ');
   let on = head.next()? == "1";
   let now = head.next()?.parse().ok()?;
   Some(Report { on, now, heard: lines.filter_map(heard).collect() })
}

/// The soonest the voice engine is asked again whose voice a stream is.
pub const ASK_MS: u64 = 3000;
/// The longest the asks about the same people wait.
pub const ASK_MOST_MS: u64 = 60_000;

/// When to ask the voice engine whose voice each stream is. One ask is about
/// 100 KB of stats. A stream still unexplained after an ask is nearly always
/// a screen share, which never turns into a voice, so asks about the same
/// people wait twice as long each time. Anyone new resets the wait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asking {
   /// When the last ask was, if there was one.
   asked: Option<u64>,
   gap:   u64,
   /// Who the last ask was about, sorted.
   about: Vec<u64>,
}

impl Asking {
   /// Whether to ask at `now` about `unknown`, the sorted people heard on
   /// streams no known voice explains.
   #[must_use]
   pub fn due(&self, unknown: &[u64], now: u64) -> bool {
      if unknown.is_empty() {
         return false;
      }
      let gap = if unknown == self.about { self.gap.max(ASK_MS) } else { ASK_MS };
      self.asked.is_none_or(|asked| now.saturating_sub(asked) >= gap)
   }

   /// An ask at `now` about `unknown`.
   pub fn asked(&mut self, unknown: Vec<u64>, now: u64) {
      self.gap = if unknown == self.about { self.gap.saturating_mul(2).clamp(ASK_MS, ASK_MOST_MS) } else { ASK_MS };
      self.about = unknown;
      self.asked = Some(now);
   }
}

/// The people in `heard` on a stream that none of `voices` explains, sorted.
#[must_use]
pub fn unknown(voices: &[(u64, u32)], heard: &[Heard]) -> Vec<u64> {
   let mut users: Vec<u64> = heard
      .iter()
      .filter(|heard| !voices.iter().any(|(user, ssrc)| *user == heard.user && heard.ids.contains(ssrc)))
      .map(|heard| heard.user)
      .collect();
   users.sort_unstable();
   users.dedup();
   users
}

/// The user and SSRC in a voice stats group's subtitle: `user <id> · SSRC <n>`.
#[must_use]
pub fn subtitle_source(subtitle: &str) -> Option<(u64, u32)> {
   let digits = |text: &str| text.split(|c: char| !c.is_ascii_digit()).next().map(str::to_owned);
   let user = digits(subtitle.strip_prefix("user ")?)?.parse().ok()?;
   let ssrc = digits(subtitle.split_once("SSRC ")?.1)?.parse().ok()?;
   Some((user, ssrc))
}

/// Someone silenced: their volume from before, and how it comes back.
#[derive(Clone, Debug)]
struct Hold {
   base:       f64,
   volume:     f64,
   /// The volume Discord was last given.
   applied:    u32,
   evidence:   u64,
   quiet:      Option<u64>,
   ticked:     u64,
   recovering: bool,
}

impl Hold {
   const fn new(base: f64, now: u64) -> Self {
      Self { base, volume: 0.0, applied: 0, evidence: now, quiet: None, ticked: now, recovering: false }
   }

   /// Whether they were mono or silent at `at`. Silence is worked out ahead of the sound that
   /// ends it, so stereo counts even at a time already called silent.
   fn observe(&mut self, safe: bool, at: u64) {
      if safe && at <= self.evidence {
         return;
      }
      let gap = at.saturating_sub(self.evidence) > MAX_GAP_MS;
      self.evidence = self.evidence.max(at);
      if !safe {
         self.quiet = None;
      } else if gap || self.quiet.is_none() {
         self.quiet = Some(at);
      } else {
         return;
      }
      self.recovering = false;
      self.volume = 0.0;
   }

   /// Their volume now, and whether it is all the way back.
   fn tick(&mut self, now: u64, quiet_ms: u64) -> (f64, bool) {
      #[expect(clippy::cast_precision_loss, reason = "at most 250")]
      let step = now.saturating_sub(self.ticked).min(250) as f64;
      self.ticked = now;
      if now.saturating_sub(self.evidence) > MAX_GAP_MS {
         self.quiet = None;
      }
      let long_enough = quiet_ms > 0 && self.quiet.is_some_and(|since| now.saturating_sub(since) >= quiet_ms);
      if !long_enough || !self.recovering {
         self.recovering = long_enough;
         self.volume = 0.0;
         return (0.0, false);
      }
      self.volume = self.base.min(self.volume + self.base * step / RECOVERY_MS);
      (self.volume, self.volume >= self.base - 0.000_01)
   }
}

#[derive(Debug)]
struct Person {
   since:     u64,
   /// How far their score and silence are worked out.
   seen:      u64,
   heard:     u64,
   score:     f64,
   pans:      VecDeque<(u64, f64)>,
   evidence:  f64,
   triggered: Option<u64>,
   cool:      u64,
   hold:      Option<Hold>,
}

impl Person {
   const fn new(now: u64) -> Self {
      Self {
         since:     now,
         seen:      now,
         heard:     now,
         score:     0.0,
         pans:      VecDeque::new(),
         evidence:  0.0,
         triggered: None,
         cool:      0,
         hold:      None,
      }
   }

   /// Silence from the last sound up to `to`.
   fn silence(&mut self, to: u64) {
      if to.saturating_sub(self.heard) > SILENT_MS {
         let from = self.seen.max(self.heard + SILENT_MS);
         let looks = i32::try_from(to.saturating_sub(from) / LOOK_MS).unwrap_or(i32::MAX);
         if looks > 0 {
            self.score *= 0.7_f64.powi(looks);
            self.evidence *= EVIDENCE_DECAY.powi(looks);
            self.seen = from + u64::from(looks.unsigned_abs()) * LOOK_MS;
         }
         if let Some(hold) = &mut self.hold {
            // The library listened the whole time, so a late look is not a gap.
            if to.saturating_sub(hold.evidence) <= KNOWN_MS {
               while hold.evidence + LOOK_MS * 2 < to {
                  hold.observe(true, hold.evidence + LOOK_MS * 2);
               }
            }
            hold.observe(true, to);
         }
      }
   }

   /// How stereo one reading is, from 0 to 1.
   fn raw(&mut self, reading: &Reading) -> f64 {
      let total = reading.left + reading.right;
      if total < NOISE_GATE {
         return 0.0;
      }
      let pan = (reading.right - reading.left) / total;
      let stereo = if reading.side > 0.0 { (reading.side / (reading.mid + reading.side) * 2.0).min(1.0) } else { 0.0 };
      self.pans.push_back((reading.at, pan));
      while self.pans.front().is_some_and(|(at, _)| reading.at.saturating_sub(*at) > PAN_WINDOW_MS) {
         self.pans.pop_front();
      }
      let (low, high) =
         self.pans.iter().fold((f64::MAX, f64::MIN), |(low, high), (_, pan)| (low.min(*pan), high.max(*pan)));
      let swing = ((high - low) / 2.0).clamp(0.0, 1.0);
      pan.abs().max(stereo).max(swing)
   }

   /// Takes one reading in. Gives back whether it is the one that silences them.
   fn hear(&mut self, reading: &Reading, config: &Config, exempt: bool) -> bool {
      if reading.at <= self.heard {
         return false;
      }
      self.silence(reading.at);
      self.heard = reading.at;
      self.seen = reading.at;
      let raw = self.raw(reading);
      self.score = if raw >= self.score { raw } else { self.score + (raw - self.score) * RELEASE };
      let db = to_db(self.score);
      if let Some(hold) = &mut self.hold {
         hold.observe(db < config.threshold - RELEASE_MARGIN_DB, reading.at);
         return false;
      }
      let counts = db >= config.threshold
         && !exempt
         && reading.at >= self.cool
         && reading.at.saturating_sub(self.since) >= JOIN_GRACE_MS;
      if !counts {
         self.evidence *= EVIDENCE_DECAY;
         return false;
      }
      self.evidence += 1.0;
      let rested = self.triggered.is_none_or(|last| reading.at.saturating_sub(last) > TRIGGER_COOLDOWN_MS);
      if self.evidence < config.needed || !rested {
         return false;
      }
      self.evidence = 0.0;
      self.triggered = Some(reading.at);
      true
   }
}

/// What to do about someone silenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fade {
   /// Nothing changed.
   Stay,
   Volume(u32),
   /// Back to this volume, and let go.
   Done(u32),
   /// Their volume was changed by someone else, so it is theirs now.
   Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
   pub user:  u64,
   /// Rounded dB, -40 to 0.
   pub db:    i32,
   pub over:  bool,
   pub muted: bool,
}

#[derive(Debug, Default)]
pub struct Guard {
   people: HashMap<u64, Person>,
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0 to 200")]
fn percent(volume: f64) -> u32 {
   volume.round().clamp(0.0, 200.0) as u32
}

impl Guard {
   /// Who is in the call now. Gives back the volumes to put back for those who left.
   pub fn keep(&mut self, here: &[u64], now: u64) -> Vec<(u64, u32)> {
      let left = self.held().into_iter().filter(|(user, _)| !here.contains(user)).collect();
      self.people.retain(|user, _| here.contains(user));
      for user in here {
         self.people.entry(*user).or_insert_with(|| Person::new(now));
      }
      left
   }

   /// Takes in someone's readings. Gives back their score in dB when they should be silenced.
   pub fn hear(&mut self, user: u64, readings: &[Reading], config: &Config, exempt: bool) -> Option<f64> {
      let person = self.people.get_mut(&user)?;
      let hit = readings.iter().any(|reading| person.hear(reading, config, exempt));
      hit.then(|| to_db(person.score))
   }

   /// Counts silence for everyone up to `now`.
   pub fn pass(&mut self, now: u64) {
      for person in self.people.values_mut() {
         person.silence(now);
      }
   }

   /// Silences someone whose volume is `volume`. `false` when there is nothing to silence.
   pub fn hold(&mut self, user: u64, volume: u32, now: u64) -> bool {
      let Some(person) = self.people.get_mut(&user).filter(|person| volume > 0 && person.hold.is_none()) else {
         return false;
      };
      person.hold = Some(Hold::new(f64::from(volume), now));
      true
   }

   /// Works out the volume of someone silenced, which Discord says is `current`.
   pub fn fade(&mut self, user: u64, current: u32, now: u64, config: &Config) -> Fade {
      let Some(person) = self.people.get_mut(&user) else {
         return Fade::Stay;
      };
      let Some(hold) = &mut person.hold else {
         return Fade::Stay;
      };
      if current != hold.applied {
         person.hold = None;
         person.cool = now + REMUTE_COOLDOWN_MS;
         return Fade::Lost;
      }
      let (volume, done) = hold.tick(now, config.unmute_ms);
      let volume = percent(volume);
      if done {
         let base = percent(hold.base);
         person.hold = None;
         person.cool = now + REMUTE_COOLDOWN_MS;
         return Fade::Done(base);
      }
      if volume == hold.applied {
         return Fade::Stay;
      }
      hold.applied = volume;
      Fade::Volume(volume)
   }

   /// Lets someone go. Gives back the volume to put back.
   pub fn release(&mut self, user: u64, now: u64) -> Option<u32> {
      let person = self.people.get_mut(&user)?;
      let hold = person.hold.take()?;
      person.cool = now + REMUTE_COOLDOWN_MS;
      Some(percent(hold.base))
   }

   /// Everyone silenced, with the volume to put back.
   #[must_use]
   pub fn held(&self) -> Vec<(u64, u32)> {
      let mut held: Vec<(u64, u32)> = self
         .people
         .iter()
         .filter_map(|(user, person)| Some((*user, percent(person.hold.as_ref()?.base))))
         .collect();
      held.sort_unstable();
      held
   }

   /// How long until the next look is worth it.
   #[must_use]
   pub fn rest(&self, now: u64, config: &Config) -> u32 {
      let close = |person: &Person| {
         person.hold.is_some() || person.evidence > 0.1 || to_db(person.score) >= config.threshold - RELEASE_MARGIN_DB
      };
      if self.people.values().any(close) {
         50
      } else if self.people.values().any(|person| now.saturating_sub(person.heard) < 3000) {
         250
      } else {
         1000
      }
   }

   #[must_use]
   pub fn standings(&self, config: &Config) -> Vec<Standing> {
      let mut all: Vec<Standing> = self
         .people
         .iter()
         .map(|(user, person)| {
            let db = to_db(person.score);
            #[expect(clippy::cast_possible_truncation, reason = "between -40 and 0")]
            let shown = db.clamp(-40.0, 0.0).round() as i32;
            Standing { user: *user, db: shown, over: db >= config.threshold, muted: person.hold.is_some() }
         })
         .collect();
      all.sort_unstable_by_key(|standing| standing.user);
      all
   }
}

/// Plugin storage keeps JSON, so both lists are one quoted string.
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

   const ANNA: u64 = 111;
   const CONFIG: Config = Config { threshold: -22.0, needed: 4.0, unmute_ms: 10_000 };

   fn stereo(at: u64, left: f64, right: f64) -> Reading {
      Reading { at, left, right, mid: f64::midpoint(left, right), side: (left - right).abs() / 2.0 }
   }

   #[test]
   fn only_streams_no_voice_explains_are_unknown() {
      let anna_voice = Heard { user: ANNA, ids: [7, 960], readings: Vec::new() };
      let anna_share = Heard { user: ANNA, ids: [8, 1920], readings: Vec::new() };
      let ben = Heard { user: 222, ids: [9, 480], readings: Vec::new() };
      let heard = [ben.clone(), anna_voice, anna_share, ben];
      assert_eq!(unknown(&[(ANNA, 7)], &heard), vec![ANNA, 222]);
      assert_eq!(unknown(&[(ANNA, 7), (ANNA, 8), (222, 9)], &heard), Vec::<u64>::new());
   }

   #[test]
   fn asks_about_the_same_people_back_off_and_someone_new_resets_them() {
      let mut asking = Asking::default();
      assert!(!asking.due(&[], 0), "nothing unknown asks nothing");
      assert!(asking.due(&[ANNA], 0));
      let mut at = 0;
      let mut gaps = Vec::new();
      for _ in 0..8 {
         asking.asked(vec![ANNA], at);
         let next = (at..).step_by(250).find(|now| asking.due(&[ANNA], *now)).unwrap();
         gaps.push(next - at);
         at = next;
      }
      assert_eq!(gaps, [3000, 6000, 12_000, 24_000, 48_000, 60_000, 60_000, 60_000]);
      assert!(asking.due(&[ANNA, 222], at + ASK_MS), "someone new waits only the shortest gap");
      asking.asked(vec![ANNA, 222], at + ASK_MS);
      assert!(!asking.due(&[ANNA, 222], at + 2 * ASK_MS - 1));
      assert!(asking.due(&[ANNA, 222], at + 2 * ASK_MS));
   }

   fn guard() -> Guard {
      let mut guard = Guard::default();
      guard.keep(&[ANNA], 0);
      guard
   }

   /// Plays from `from` for `for_ms`, one reading each 50 ms. Gives back when it triggered.
   fn play(guard: &mut Guard, from: u64, for_ms: u64, left: f64, right: f64) -> Option<u64> {
      (from..from + for_ms)
         .step_by(50)
         .find(|at| guard.hear(ANNA, &[stereo(*at, left, right)], &CONFIG, false).is_some())
   }

   /// Looks every 50 ms until `to` with `volume` as Discord's, following each change.
   fn fade(guard: &mut Guard, from: u64, to: u64, volume: &mut u32) -> Option<u64> {
      for at in (from..to).step_by(50) {
         guard.pass(at);
         match guard.fade(ANNA, *volume, at, &CONFIG) {
            Fade::Volume(percent) => *volume = percent,
            Fade::Done(percent) => {
               *volume = percent;
               return Some(at);
            },
            Fade::Stay => {},
            Fade::Lost => panic!("lost at {at}"),
         }
      }
      None
   }

   #[test]
   fn centred_mono_is_never_touched() {
      let mut guard = guard();
      assert_eq!(play(&mut guard, 50, 60_000, 0.4, 0.4), None);
      assert_eq!(guard.standings(&CONFIG)[0].db, -40);
   }

   #[test]
   fn stereo_triggers_after_the_join_grace() {
      let mut guard = guard();
      // Four looks over the threshold, the first a second after they joined.
      assert_eq!(play(&mut guard, 50, 5000, 0.4, 0.1), Some(1150));
      assert!(guard.standings(&CONFIG)[0].over);
   }

   #[test]
   fn quiet_stereo_under_the_gate_and_the_exempt_are_left() {
      let mut guard = guard();
      assert_eq!(play(&mut guard, 50, 5000, 0.006, 0.001), None);
      let loud: Vec<Reading> = (101..200).map(|look| stereo(look * 50, 0.4, 0.0)).collect();
      assert_eq!(guard.hear(ANNA, &loud, &CONFIG, true), None);
   }

   #[test]
   fn panning_around_still_counts_while_they_pass_the_centre() {
      let mut guard = guard();
      guard.hear(ANNA, &[stereo(50, 0.6, 0.2), stereo(100, 0.2, 0.6)], &CONFIG, true);
      let centred = |from: u64, to: u64| -> Vec<Reading> {
         (from..to).step_by(50).map(|at| stereo(at, 0.4, 0.4)).collect()
      };
      guard.hear(ANNA, &centred(150, 4000), &CONFIG, true);
      assert!((guard.people[&ANNA].score - 0.5).abs() < 1e-6);
      guard.hear(ANNA, &centred(4000, 8000), &CONFIG, true);
      assert!(guard.people[&ANNA].score < 1e-6);
   }

   #[test]
   fn silence_brings_the_volume_back_smoothly() {
      let mut guard = guard();
      let at = play(&mut guard, 50, 5000, 0.4, 0.1).unwrap();
      assert!(guard.hold(ANNA, 80, at));
      let mut volume = 0;
      assert_eq!(fade(&mut guard, at + 50, at + 10_100, &mut volume), None);
      assert_eq!(volume, 0);
      assert_eq!(fade(&mut guard, at + 10_100, at + 11_000, &mut volume), None);
      assert!((1..80).contains(&volume), "{volume}");
      assert!(fade(&mut guard, at + 11_000, at + 13_000, &mut volume).is_some());
      assert_eq!(volume, 80);
      assert!(guard.held().is_empty());
   }

   #[test]
   fn stereo_again_starts_the_wait_over() {
      let mut guard = guard();
      let at = play(&mut guard, 50, 5000, 0.4, 0.1).unwrap();
      guard.hold(ANNA, 100, at);
      let mut volume = 0;
      assert_eq!(fade(&mut guard, at + 50, at + 9000, &mut volume), None);
      guard.hear(ANNA, &[stereo(at + 9000, 0.4, 0.1)], &CONFIG, false);
      assert_eq!(fade(&mut guard, at + 9050, at + 19_000, &mut volume), None);
      assert_eq!(volume, 0);
   }

   #[test]
   fn a_late_look_does_not_start_the_wait_over() {
      let mut guard = guard();
      let at = play(&mut guard, 50, 5000, 0.4, 0.1).unwrap();
      guard.hold(ANNA, 100, at);
      let mut volume = 0;
      fade(&mut guard, at + 50, at + 5000, &mut volume);
      assert!(fade(&mut guard, at + 5900, at + 13_000, &mut volume).is_some());
   }

   #[test]
   fn off_keeps_them_silenced() {
      let mut guard = guard();
      guard.hold(ANNA, 100, 0);
      let config = Config { unmute_ms: 0, ..CONFIG };
      for at in (50..60_000).step_by(50) {
         guard.pass(at);
         assert_eq!(guard.fade(ANNA, 0, at, &config), Fade::Stay);
      }
      assert_eq!(guard.release(ANNA, 60_000), Some(100));
   }

   #[test]
   fn a_volume_set_by_hand_wins() {
      let mut guard = guard();
      guard.hold(ANNA, 100, 0);
      assert_eq!(guard.fade(ANNA, 45, 50, &CONFIG), Fade::Lost);
      assert!(guard.held().is_empty());
      // And they are left alone for five seconds.
      assert_eq!(play(&mut guard, 100, 4900, 0.4, 0.0), None);
   }

   #[test]
   fn leaving_gives_the_volume_back_and_silent_people_stay_silent() {
      let mut guard = guard();
      assert!(!guard.hold(ANNA, 0, 0));
      assert!(guard.hold(ANNA, 70, 0));
      assert!(!guard.hold(ANNA, 0, 0));
      assert_eq!(guard.keep(&[], 50), [(ANNA, 70)]);
   }

   #[test]
   fn looks_are_rare_until_something_is_stereo() {
      let mut guard = guard();
      assert_eq!(guard.rest(10_000, &CONFIG), 1000);
      guard.hear(ANNA, &[stereo(10_000, 0.3, 0.3)], &CONFIG, false);
      assert_eq!(guard.rest(10_050, &CONFIG), 250);
      guard.hear(ANNA, &[stereo(10_050, 0.3, 0.2)], &CONFIG, false);
      assert_eq!(guard.rest(10_100, &CONFIG), 50);
   }

   #[test]
   fn reads_the_librarys_reply() {
      let report = parse("1 900 5 4 4\n111 7 960 850,50000,0,25000,25000 895,1,2,3,4\nnonsense").unwrap();
      assert!(report.on);
      assert_eq!(report.now, 900);
      assert_eq!(report.heard.len(), 1);
      assert_eq!(report.heard[0].ids, [7, 960]);
      assert_eq!(report.heard[0].readings[0], Reading { at: 850, left: 0.5, right: 0.0, mid: 0.25, side: 0.25 });
      assert_eq!(parse("0 3 0 0 0").unwrap().heard, []);
      assert_eq!(parse(""), None);
   }

   #[test]
   fn reads_settings_subtitles_and_saved_lists() {
      assert!((threshold(5.0) + 22.0).abs() < 1e-9);
      assert!((threshold(-90.0) + 40.0).abs() < 1e-9);
      assert!((needed(7.0) - 4.0).abs() < 1e-9);
      assert!((needed(10.0) - 1.0).abs() < 1e-9);
      assert_eq!(subtitle_source("user 123 · SSRC 456"), Some((123, 456)));
      assert_eq!(subtitle_source("user 123"), None);
      assert_eq!(decode(&encode(&[(1, 80), (2, 200)])), [(1, 80), (2, 200)]);
      assert_eq!(decode_ids(&encode_ids(&[5, 6])), [5, 6]);
      assert_eq!(decode_ids("\"\""), []);
   }
}
