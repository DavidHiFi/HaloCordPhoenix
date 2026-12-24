//! Levels of the microphone frames the encoder is given, gathered on the encoding thread with
//! atomics only (no locks, no allocation) and read once a second by the report thread.

use std::sync::atomic::{
   AtomicU32,
   AtomicU64,
   Ordering,
};

/// Fixed point for the sum of squares: each sample's square times 2^24.
const SCALE: f64 = 16_777_216.0;

pub struct Meter {
   frames:     AtomicU32,
   frame_size: AtomicU32,
   channels:   AtomicU32,
   /// Largest absolute sample, as `f32` bits (non-negative floats order like their bits).
   peak:       AtomicU32,
   squares:    AtomicU64,
   samples:    AtomicU64,
}

/// One second's worth, as the report prints it.
#[derive(Debug, PartialEq)]
pub struct Second {
   pub frames:     u32,
   pub frame_size: u32,
   pub channels:   u32,
   pub peak_db:    f64,
   pub rms_db:     f64,
}

/// Decibels relative to full scale, floored at -120.
#[must_use]
pub fn dbfs(amplitude: f64) -> f64 {
   if amplitude <= 1e-6 {
      -120.0
   } else {
      20.0 * amplitude.log10()
   }
}

impl Meter {
   #[must_use]
   pub const fn new() -> Self {
      Self {
         frames:     AtomicU32::new(0),
         frame_size: AtomicU32::new(0),
         channels:   AtomicU32::new(0),
         peak:       AtomicU32::new(0),
         squares:    AtomicU64::new(0),
         samples:    AtomicU64::new(0),
      }
   }

   /// Adds one frame of interleaved samples.
   pub fn add(&self, samples: &[f32], channels: u32, frame_size: u32) {
      let mut peak = 0.0_f32;
      let mut squares = 0.0_f64;
      for &sample in samples {
         let magnitude = if sample.is_finite() { sample.abs().min(4.0) } else { 0.0 };
         peak = peak.max(magnitude);
         squares += f64::from(magnitude) * f64::from(magnitude);
      }
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "at most 11520 samples of at most 16 each, times 2^24, fits in u64"
      )]
      let fixed = (squares * SCALE) as u64;
      self.squares.fetch_add(fixed, Ordering::Relaxed);
      self.samples.fetch_add(samples.len() as u64, Ordering::Relaxed);
      self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
      self.frame_size.store(frame_size, Ordering::Relaxed);
      self.channels.store(channels, Ordering::Relaxed);
      self.frames.fetch_add(1, Ordering::Relaxed);
   }

   /// What was added since the last call, or `None` when no frame was.
   pub fn take(&self) -> Option<Second> {
      let frames = self.frames.swap(0, Ordering::Relaxed);
      let peak = f32::from_bits(self.peak.swap(0, Ordering::Relaxed));
      let squares = self.squares.swap(0, Ordering::Relaxed);
      let samples = self.samples.swap(0, Ordering::Relaxed);
      if frames == 0 || samples == 0 {
         return None;
      }
      #[expect(clippy::cast_precision_loss, reason = "a level needs no more than 52 bits")]
      let mean = squares as f64 / SCALE / samples as f64;
      Some(Second {
         frames,
         frame_size: self.frame_size.load(Ordering::Relaxed),
         channels: self.channels.load(Ordering::Relaxed),
         peak_db: dbfs(f64::from(peak)),
         rms_db: dbfs(mean.sqrt()),
      })
   }
}

impl Default for Meter {
   fn default() -> Self {
      Self::new()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn full_scale_square_wave_is_zero_db() {
      let meter = Meter::new();
      let frame = [1.0_f32, -1.0].repeat(480);
      meter.add(&frame, 1, 960);
      let second = meter.take().expect("one frame");
      assert_eq!(second.frames, 1);
      assert!(second.peak_db.abs() < 1e-9);
      assert!(second.rms_db.abs() < 1e-6);
   }

   #[test]
   fn half_scale_sine_has_minus_nine_db_rms() {
      let meter = Meter::new();
      #[expect(clippy::cast_possible_truncation, reason = "test signal")]
      let frame = (0..960)
         .map(|n| (0.5 * (f64::from(n) * std::f64::consts::TAU / 48.0).sin()) as f32)
         .collect::<Vec<_>>();
      meter.add(&frame, 1, 960);
      let second = meter.take().expect("one frame");
      assert!((second.peak_db + 6.02).abs() < 0.1, "{}", second.peak_db);
      assert!((second.rms_db + 9.03).abs() < 0.1, "{}", second.rms_db);
   }

   #[test]
   fn silence_floors_and_nothing_is_none() {
      let meter = Meter::new();
      assert_eq!(meter.take(), None);
      meter.add(&[0.0; 960], 1, 960);
      assert_eq!(meter.take().map(|second| second.rms_db), Some(-120.0));
      meter.add(&[f32::NAN; 4], 2, 2);
      assert_eq!(meter.take().map(|second| second.peak_db), Some(-120.0));
   }
}
