//! Voice meters the host draws on people's rows in voice channels and on call
//! tiles, for plugins that ask for one with a piece of text starting
//! [`SPEC`]. Their levels come from the voice sampler and move in the scene
//! itself ([`crate::gpui_theme`]), so a level never redraws Discord: a window
//! only presents its last scene again.
//!
//! Nothing runs without a plugin decorating a row or a tile, and outside a
//! call the sampler only looks once a second until nothing asked for a meter
//! for a while.

use std::{
   cell::Cell,
   collections::HashMap,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU32,
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use phoenix_runtime::{
   Decoration,
   wasm::voice::{
      self,
      Level,
   },
};

use crate::{
   frames,
   gpui::{
      self,
      RawDiv,
      now_ms,
   },
};

/// How a piece's text asks for a meter in its place, then `key=value` pairs
/// joined by `&`: `side` (`left`, `right`) and `height` (percent) for tiles,
/// `floor` (dB), `peak` (`0`, `1`), `self` (`0` leaves the account's own voice
/// out) and `fps` for every meter.
pub const SPEC: &str = "sunbird:voice-meter?";

/// The quietest level a bar may end at, in dB.
const FLOOR_RANGE: std::ops::RangeInclusive<f32> = -100.0..=-1.0;
/// How fast a bar rises and falls: the time constants in milliseconds.
const ATTACK_MS: f32 = 25.0;
const RELEASE_MS: f32 = 120.0;
/// How long a peak line stays before it falls, and how fast it does.
const PEAK_HOLD_MS: u64 = 1500;
const PEAK_FALL_DB_PER_S: f32 = 12.0;
/// The smallest change of a bar worth a frame.
const STEP: f32 = 0.002;
/// How long a stream missing from the statistics keeps its meter.
const KEPT_MS: u64 = 3000;
/// How long the sampler looks for a call after the last meter was asked for.
const IDLE_MS: u64 = 30_000;
const IDLE_TICK: Duration = Duration::from_secs(1);
/// How often levels are read while no window shows a meter.
const HIDDEN_TICK: Duration = Duration::from_millis(200);
/// The most meters one session numbers; a marker's hue holds the number.
const SLOTS: usize = 4096;

static ARMED: AtomicBool = AtomicBool::new(false);
static WATCHING: AtomicBool = AtomicBool::new(false);
static REQUESTED: AtomicU64 = AtomicU64::new(0);
static FLOOR: AtomicU32 = AtomicU32::new((-60.0f32).to_bits());
static PEAK: AtomicBool = AtomicBool::new(true);
static FPS: AtomicU32 = AtomicU32::new(15);
static STATE: Mutex<State> = Mutex::new(State::new());

thread_local! {
   /// Whether a scene drawn on this thread since the last look had meters.
   static DRAWN: Cell<bool> = const { Cell::new(false) };
}

/// What a plugin asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
   pub right:  bool,
   /// The share of the tile the meter takes, `0.0..=1.0`.
   pub height: f32,
   pub floor:  f32,
   pub peak:   bool,
   /// Whether the account's own voice has a meter. Its stream always does.
   pub me:     bool,
   pub fps:    u32,
}

impl Spec {
   /// Reads a piece's text, `None` when it asks for no meter. Unknown keys and
   /// bad values keep the defaults.
   pub fn parse(text: &str) -> Option<Self> {
      let mut spec = Self {
         right:  true,
         height: 0.5,
         floor:  -60.0,
         peak:   true,
         me:     true,
         fps:    15,
      };
      for (key, value) in text
         .strip_prefix(SPEC)?
         .split('&')
         .filter_map(|pair| pair.split_once('='))
      {
         match key {
            "side" => spec.right = value != "left",
            "height" => {
               if let Ok(percent) = value.parse::<f32>() {
                  spec.height = percent.clamp(10.0, 100.0) / 100.0;
               }
            },
            "floor" => {
               if let Ok(floor) = value.parse::<f32>() {
                  spec.floor = floor.clamp(*FLOOR_RANGE.start(), *FLOOR_RANGE.end());
               }
            },
            "peak" => spec.peak = value != "0",
            "self" => spec.me = value != "0",
            "fps" => spec.fps = value.parse().unwrap_or(spec.fps),
            _ => {},
         }
      }
      // A NaN survives `clamp`.
      (spec.height.is_finite() && spec.floor.is_finite()).then_some(spec)
   }

   /// Takes this as what every meter measures by.
   fn adopt(&self) {
      FLOOR.store(self.floor.to_bits(), Ordering::Relaxed);
      PEAK.store(self.peak, Ordering::Relaxed);
      FPS.store(self.fps, Ordering::Relaxed);
   }
}

/// A bar's level and its peak line, as shares of its height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Meter {
   level:   f32,
   peak:    f32,
   peak_at: u64,
   seen:    u64,
}

impl Meter {
   /// Moves towards `db` at `now`.
   fn step(&mut self, db: f32, floor: f32, now: u64) {
      let target = ((db - floor) / -floor).clamp(0.0, 1.0);
      let before = if self.seen == 0 { now } else { self.seen };
      self.level = if self.seen == 0 {
         target
      } else {
         let tau = if target >= self.level {
            ATTACK_MS
         } else {
            RELEASE_MS
         };
         let left = (-millis(now.saturating_sub(before)) / tau).exp();
         (self.level - target).mul_add(left, target)
      };
      self.seen = now.max(1);
      if target >= self.peak {
         self.peak = target;
         self.peak_at = now;
      } else {
         let held = before.max(self.peak_at + PEAK_HOLD_MS);
         let fall = PEAK_FALL_DB_PER_S * millis(now.saturating_sub(held)) / (1000.0 * -floor);
         self.peak = (self.peak - fall).max(self.level);
      }
   }
}

#[expect(
   clippy::cast_precision_loss,
   reason = "only the first few seconds matter"
)]
const fn millis(ms: u64) -> f32 {
   ms as f32
}

/// Whose meter it is: the user, and whether it's their screen share.
type Key = (u64, bool);

struct State {
   /// Each person's number, kept for the session.
   slots:   Option<HashMap<Key, u16>>,
   meters:  Vec<Meter>,
   /// Who is in the call the account is in, and when they last were.
   present: Vec<(Key, u64)>,
   /// The account, once its microphone was heard.
   me:      Option<u64>,
}

impl State {
   const fn new() -> Self {
      Self {
         slots:   None,
         meters:  Vec::new(),
         present: Vec::new(),
         me:      None,
      }
   }

   fn slot(&mut self, key: Key) -> Option<u16> {
      let slots = self.slots.get_or_insert_default();
      if let Some(&slot) = slots.get(&key) {
         return Some(slot);
      }
      if self.meters.len() >= SLOTS {
         return None;
      }
      let slot = u16::try_from(self.meters.len()).ok()?;
      self.meters.push(Meter::default());
      slots.insert(key, slot);
      Some(slot)
   }

   /// The number of someone in the call, `None` for the account itself when
   /// `me` is off.
   fn present(&mut self, (user, stream): Key, me: bool) -> Option<u16> {
      let hidden = !me && !stream && self.me == Some(user);
      let here = self.present.iter().any(|known| known.0 == (user, stream));
      (here && !hidden)
         .then(|| self.slot((user, stream)))
         .flatten()
   }

   /// Takes one reading: whether anyone came or went, and whether any meter
   /// moved.
   fn take(&mut self, levels: &[Level], muted: bool, floor: f32, now: u64) -> (bool, bool) {
      let had = self.present.len();
      self.present.retain(|&((user, stream), seen)| {
         let still = levels
            .iter()
            .any(|level| level.user == user && level.stream == stream);
         still || (stream && !levels.is_empty() && now.saturating_sub(seen) < KEPT_MS)
      });
      let mut changed = self.present.len() != had;
      let mut moved = false;
      for level in levels {
         let key = (level.user, level.stream);
         if level.mine && !level.stream {
            self.me = Some(level.user);
         }
         let Some(slot) = self.slot(key).map(usize::from) else {
            continue;
         };
         if let Some(known) = self.present.iter_mut().find(|known| known.0 == key) {
            known.1 = now;
         } else {
            self.present.push((key, now));
            changed = true;
            // From nothing, as for anyone who just joined.
            self.meters[slot] = Meter::default();
         }
         let meter = &mut self.meters[slot];
         let before = *meter;
         meter.step(heard_db(level, muted, floor, now), floor, now);
         moved |=
            (meter.level - before.level).abs() > STEP || (meter.peak - before.peak).abs() > STEP;
      }
      // A stream the statistics skipped falls silent instead of freezing.
      for &(key, seen) in &self.present {
         if seen != now
            && let Some(&slot) = self.slots.as_ref().and_then(|slots| slots.get(&key))
         {
            self.meters[usize::from(slot)].step(f32::NEG_INFINITY, floor, now);
            moved = true;
         }
      }
      (changed, moved)
   }
}

/// The dB a meter moves to for `level`. The voice engine measures other people
/// about once a second and says live who is speaking, so their meter moves
/// with the wobble the `TestCord` plugin used for speakers it had no level of.
fn heard_db(level: &Level, muted: bool, floor: f32, now: u64) -> f32 {
   if level.mine && !level.stream {
      return if muted { f32::NEG_INFINITY } else { level.db };
   }
   if !level.speaking {
      return f32::NEG_INFINITY;
   }
   let id = level.user.to_string();
   let first = id.bytes().next().unwrap_or_default();
   #[expect(
      clippy::cast_precision_loss,
      reason = "a phase, its time kept small first"
   )]
   let wave = {
      let turn = millis(now % 1_000_000) / 110.0;
      (id.len() as f32)
         .mul_add(1.7, turn + f32::from(first % 7))
         .sin()
   };
   let amp = if level.db > floor {
      10.0f32.powf(level.db / 20.0) * 0.3125f32.mul_add(wave, 1.0)
   } else {
      0.1f32.mul_add(wave, 0.32)
   };
   20.0 * amp.clamp(1e-5, 1.0).log10()
}

fn state() -> MutexGuard<'static, State> {
   STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether meters move, so drawing looks for them.
pub fn armed() -> bool {
   ARMED.load(Ordering::Acquire)
}

/// What `slot`'s meter shows now, its peak line left out when off or too low
/// to draw. `None` when the account left the call.
pub fn shown(slot: u16) -> Option<(f32, Option<f32>)> {
   if !armed() {
      return None;
   }
   let meter = *state().meters.get(usize::from(slot))?;
   let peak = PEAK.load(Ordering::Relaxed) && meter.peak > 0.01;
   Some((meter.level, peak.then_some(meter.peak)))
}

/// Notes that the scene being drawn on this thread has meters.
pub fn note_drawn() {
   DRAWN.set(true);
}

/// Whether a scene drawn on this thread since the last call had meters.
pub fn take_drawn() -> bool {
   DRAWN.replace(false)
}

/// The number of a person's meter, or of their screen share's, while they're
/// in the call the account is in. `me` is whether the account's own voice has
/// one. Asking keeps the sampler looking.
pub fn slot(user: u64, stream: bool, me: bool) -> Option<u16> {
   REQUESTED.store(now_ms(), Ordering::Relaxed);
   if !WATCHING.swap(true, Ordering::AcqRel) {
      voice::watch_host(heard);
   }
   state().present((user, stream), me)
}

/// Whether any plugin decorates a place that takes meters.
fn wanted() -> bool {
   [
      Decoration::VoiceUser,
      Decoration::CallTile,
      Decoration::StreamTile,
   ]
   .into_iter()
   .any(phoenix_runtime::wasm_decorates)
}

/// Takes the sampler's reading, on its thread, and says when the next is due.
fn heard(levels: &[Level], muted: bool) -> Option<Duration> {
   let wanted = wanted();
   let levels = if wanted { levels } else { &[] };
   let now = now_ms();
   let floor = f32::from_bits(FLOOR.load(Ordering::Relaxed));
   let (changed, moved) = state().take(levels, muted, floor, now);
   ARMED.store(!levels.is_empty(), Ordering::Release);
   if changed {
      // Rows and tiles gain or lose their bars, which takes a render.
      crate::accessories::invalidate_discord_windows();
   }
   if levels.is_empty() {
      frames::hold_damage_off(false);
      if wanted && now.saturating_sub(REQUESTED.load(Ordering::Relaxed)) < IDLE_MS {
         return Some(IDLE_TICK);
      }
      WATCHING.store(false, Ordering::Release);
      return None;
   }
   if moved {
      frames::present_meters();
   }
   let tick = voice::every(FPS.load(Ordering::Relaxed));
   Some(if frames::meters_shown() {
      tick
   } else {
      tick.max(HIDDEN_TICK)
   })
}

/// A marker: one part of a bar, drawn over its whole inside and cut to size in
/// the scene. Its color says which part of which meter it is, so it needs no
/// id or state of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
   pub slot: u16,
   pub part: Part,
   /// On a call tile, where bars are twice as wide as on a row.
   pub tile: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
   /// Green, up to half.
   Low,
   /// Green to yellow, up to three quarters.
   Middle,
   /// Yellow to red.
   High,
   Peak,
}

/// The saturation only markers have, about `0.0031`.
const MAGIC: f32 = f32::from_bits(0x3B4D_5631);
/// A marker's opacity: under 1, so nothing takes it for covering what's below,
/// and what the opacity of the elements around it multiplies.
pub const MARKER_ALPHA: f32 = 0.99;
const HUES: f32 = 4096.0;
const LIGHTS: f32 = 1024.0;

impl Marker {
   pub fn color(self) -> [f32; 4] {
      let part = match self.part {
         Part::Low => 0.0,
         Part::Middle => 1.0,
         Part::High => 2.0,
         Part::Peak => 3.0,
      };
      let kind = if self.tile { part + 4.0 } else { part };
      // Both divide by a power of two, so they come back exactly.
      [
         f32::from(self.slot) / HUES,
         MAGIC,
         kind / LIGHTS,
         MARKER_ALPHA,
      ]
   }

   pub fn of([h, s, l, _]: [f32; 4]) -> Option<Self> {
      if s.to_bits() != MAGIC.to_bits() {
         return None;
      }
      let whole = |value: f32, most: f32| {
         ((0.0..most).contains(&value) && value.fract() == 0.0).then_some(value)
      };
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "whole and in range"
      )]
      let (slot, kind) = (
         whole(h * HUES, HUES)? as u16,
         whole(l * LIGHTS, 8.0)? as u8,
      );
      Some(Self {
         slot,
         part: match kind % 4 {
            0 => Part::Low,
            1 => Part::Middle,
            2 => Part::High,
            _ => Part::Peak,
         },
         tile: kind >= 4,
      })
   }
}

/// Where a meter goes, which sets the size of its bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
   Row,
   Tile,
}

/// A bar's border, `rgba(144, 144, 144, 0.35)`.
const BORDER: u32 = 0x5990_9090;
const BLACK: u32 = 0xFF00_0000;
/// The line between the bars, `rgba(235, 235, 235, 0.6)`.
const DIVIDER: u32 = 0x99EB_EBEB;

/// The meter numbered `slot`: its left and right bars with a line between.
pub fn element(slot: u16, place: Place, spec: &Spec) -> Option<RawDiv> {
   spec.adopt();
   let (width, gap) = match place {
      Place::Row => (4.0, 2.0),
      Place::Tile => (8.0, 4.0),
   };
   let mut meter = gpui::flex(gpui::raw_div()?)?;
   gpui::style_div(&mut meter, |s| {
      s.float(s.at.flex_shrink, 0.0);
      match place {
         Place::Row => s.length(s.at.size[1], gpui::zoomed(18.0)),
         Place::Tile => {
            s.set(s.at.position, gpui::POSITION_ABSOLUTE);
            let [top, right, bottom, left] = s.at.inset;
            s.lengths(&[top, bottom], gpui::fraction((1.0 - spec.height) / 2.0));
            s.length(if spec.right { right } else { left }, gpui::zoomed(18.0));
            s.lengths(&[s.at.padding[0], s.at.padding[2]], gpui::zoomed(5.0));
         },
      }
   });
   let mut between = gpui::flex(gpui::raw_div()?)?;
   gpui::style_div(&mut between, |s| {
      s.float(s.at.flex_shrink, 0.0);
      s.length(s.at.size[0], gpui::zoomed(gap));
      s.length(s.at.padding[3], gpui::zoomed((gap - 1.0) / 2.0));
   });
   let mut line = gpui::raw_div()?;
   gpui::style_div(&mut line, |s| {
      s.float(s.at.flex_shrink, 0.0);
      s.length(s.at.size[0], gpui::zoomed(1.0));
      s.solid_background(gpui::argb_to_hsla(DIVIDER));
   });
   let tile = place == Place::Tile;
   let meter = gpui::push_div(meter, bar(slot, width, tile)?);
   let meter = gpui::push_div(meter, gpui::push_div(between, line));
   Some(gpui::push_div(meter, bar(slot, width, tile)?))
}

fn bar(slot: u16, width: f32, tile: bool) -> Option<RawDiv> {
   let mut bar = gpui::raw_div()?;
   gpui::style_div(&mut bar, |s| {
      s.float(s.at.flex_shrink, 0.0);
      s.length(s.at.size[0], gpui::zoomed(width));
      s.lengths(&s.at.border_widths, gpui::zoomed(1.0));
      s.lengths(&s.at.corner_radii, gpui::zoomed(2.0));
      s.hsla(s.at.border_color, gpui::argb_to_hsla(BORDER));
      s.solid_background(gpui::argb_to_hsla(BLACK));
   });
   for part in [Part::Low, Part::Middle, Part::High, Part::Peak] {
      let mut marker = gpui::raw_div()?;
      gpui::style_div(&mut marker, |s| {
         s.set(s.at.position, gpui::POSITION_ABSOLUTE);
         s.lengths(&s.at.inset, gpui::gpui_px(0.0));
         s.solid_background(Marker { slot, part, tile }.color());
      });
      bar = gpui::push_div(bar, marker);
   }
   Some(bar)
}

#[cfg(test)]
mod tests {
   use super::*;

   const QUIET: f32 = -60.0;

   const fn level(user: u64, db: f32, speaking: bool, stream: bool) -> Level {
      Level {
         user,
         db,
         speaking,
         stream,
         mine: false,
         age_ms: 0,
      }
   }

   fn close(a: f32, b: f32) -> bool {
      (a - b).abs() < 0.001
   }

   #[test]
   fn a_spec_reads_back() {
      let spec = Spec::parse("sunbird:voice-meter?side=left&height=80&floor=-40&peak=0&self=0&fps=20");
      assert_eq!(
         spec,
         Some(Spec {
            right:  false,
            height: 0.8,
            floor:  -40.0,
            peak:   false,
            me:     false,
            fps:    20,
         })
      );
   }

   #[test]
   fn a_broken_spec_keeps_the_defaults() {
      let spec = Spec::parse("sunbird:voice-meter?height=x&floor=9&later=1").unwrap();
      assert!(close(spec.height, 0.5) && close(spec.floor, -1.0) && spec.right && spec.peak);
      assert_eq!(Spec::parse("sunbird:voice-meter?height=NaN"), None);
      assert_eq!(Spec::parse("hello"), None);
   }

   #[test]
   fn markers_survive_their_color() {
      for slot in [0, 1, 2, 777, 4095] {
         for part in [Part::Low, Part::Middle, Part::High, Part::Peak] {
            for tile in [false, true] {
               let marker = Marker { slot, part, tile };
               assert_eq!(Marker::of(marker.color()), Some(marker));
            }
         }
      }
   }

   #[test]
   fn ordinary_colors_are_no_markers() {
      assert_eq!(Marker::of([0.0, 0.0, 0.0, 1.0]), None);
      assert_eq!(Marker::of(gpui::argb_to_hsla(0xFF89_B4FA)), None);
      assert_eq!(Marker::of([0.5, MAGIC, 0.3, 1.0]), None);
      assert_eq!(Marker::of([f32::NAN, MAGIC, 0.0, 1.0]), None);
   }

   #[test]
   fn the_first_reading_jumps_and_later_ones_glide() {
      let mut meter = Meter::default();
      meter.step(-30.0, QUIET, 1000);
      assert!(close(meter.level, 0.5) && close(meter.peak, 0.5));
      meter.step(f32::NEG_INFINITY, QUIET, 1120);
      assert!(close(meter.level, 0.5 * (-1.0f32).exp()));
      assert!(close(meter.peak, 0.5));
   }

   #[test]
   fn a_peak_holds_then_falls_to_the_bar() {
      let mut meter = Meter::default();
      meter.step(0.0, QUIET, 1000);
      meter.step(f32::NEG_INFINITY, QUIET, 2500);
      assert!(close(meter.peak, 1.0));
      meter.step(f32::NEG_INFINITY, QUIET, 3500);
      assert!(close(meter.peak, 0.8));
      meter.step(f32::NEG_INFINITY, QUIET, 60_000);
      assert!(close(meter.peak, meter.level));
   }

   #[test]
   fn people_come_and_go() {
      let mut state = State::new();
      let here = [
         level(7, -20.0, true, false),
         level(8, -100.0, false, false),
      ];
      assert!(state.take(&here, false, QUIET, 1000).0);
      assert!(!state.take(&here, false, QUIET, 1066).0);
      assert!(state.meters[0].level > 0.5 && close(state.meters[1].level, 0.0));
      assert!(state.take(&here[..1], false, QUIET, 1132).0);
      assert!(state.take(&[], false, QUIET, 1200).0);
      assert!(state.present.is_empty());
      // They get the same meter back.
      state.take(&here[1..], false, QUIET, 5000);
      assert_eq!(state.slot((8, false)), Some(1));
   }

   #[test]
   fn a_stream_the_statistics_skip_keeps_its_meter_for_a_while() {
      let mut state = State::new();
      let both = [level(7, -20.0, true, false), level(7, -20.0, true, true)];
      state.take(&both, false, QUIET, 1000);
      assert!(!state.take(&both[..1], false, QUIET, 2000).0);
      assert!(state.take(&both[..1], false, QUIET, 5000).0);
      assert_eq!(state.present.len(), 1);
   }

   #[test]
   fn the_account_can_leave_its_own_voice_out() {
      let mut state = State::new();
      let mut mine = level(7, -20.0, true, false);
      mine.mine = true;
      let mut stream = level(7, -20.0, true, true);
      stream.mine = true;
      state.take(
         &[mine, stream, level(8, -20.0, true, false)],
         false,
         QUIET,
         1000,
      );
      assert!(state.present((7, false), true).is_some());
      assert_eq!(state.present((7, false), false), None);
      assert!(state.present((7, true), false).is_some());
      assert!(state.present((8, false), false).is_some());
      assert_eq!(state.present((9, false), true), None);
   }

   #[test]
   fn silence_and_mute_show_nothing() {
      let mut mine = level(7, -10.0, true, false);
      mine.mine = true;
      assert!(close(heard_db(&mine, false, QUIET, 0), -10.0));
      assert!(heard_db(&mine, true, QUIET, 0) < QUIET);
      assert!(heard_db(&level(8, -10.0, false, false), false, QUIET, 0) < QUIET);
      // A speaker the statistics have no level of yet still moves.
      let db = heard_db(&level(8, -100.0, true, false), false, QUIET, 0);
      assert!((-14.0..=-7.0).contains(&db));
   }
}
