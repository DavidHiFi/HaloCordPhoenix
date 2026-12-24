//! Who has a camera on in your call. Kept free of the SDK so it tests on the host.

use std::collections::HashMap;

/// Cameras last seen in the call you are in.
#[derive(Default)]
pub struct Cameras {
   call:  Option<u64>,
   state: HashMap<u64, bool>,
}

impl Cameras {
   /// You joined `call`, or left voice with none. Everything seen before is forgotten.
   pub fn join(&mut self, call: Option<u64>) {
      if self.call != call {
         self.call = call;
         self.state.clear();
      }
   }

   pub fn call(&self) -> Option<u64> {
      self.call
   }

   /// Someone's voice state: whether their camera just turned on (`Some(true)`) or off
   /// (`Some(false)`), or none when it did not change or they are not in your call. The first
   /// state seen for a person only sets what they have, as in the original.
   pub fn update(&mut self, user: u64, channel: Option<u64>, video: Option<bool>) -> Option<bool> {
      if self.call.is_none() || channel != self.call {
         self.state.remove(&user);
         return None;
      }
      let video = video?;
      let before = self.state.insert(user, video)?;
      (before != video).then_some(video)
   }
}

/// What the banner says.
pub fn text(name: &str, on: bool) -> String {
   let name = if name.trim().is_empty() { "Someone" } else { name.trim() };
   format!("{name} turned their camera {}", if on { "on" } else { "off" })
}

/// A volume setting as the 0 to 100 `play_sound` takes.
#[must_use]
pub fn volume(percent: f64) -> u8 {
   if !percent.is_finite() {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0 to 100")]
   let out = percent.clamp(0.0, 100.0).round() as u8;
   out
}

const RATE: u32 = 22_050;

/// Two soft notes, rising when a camera turns on and falling when it turns off, as a 16-bit
/// mono WAV for `play_sound`.
#[must_use]
pub fn chime(on: bool) -> Vec<u8> {
   let (low, high) = (659.25, 987.77);
   let notes = if on { [(low, 0.09), (high, 0.16)] } else { [(high, 0.09), (low, 0.16)] };
   let mut samples = Vec::new();
   for (freq, length) in notes {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "under a second of samples")]
      let count = (f64::from(RATE) * length) as usize;
      for i in 0..count {
         #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
         let (t, done) = (i as f64 / f64::from(RATE), i as f64 / count as f64);
         let attack = (t / 0.006).min(1.0);
         let fade = (1.0 - done).powi(3);
         let wave = (std::f64::consts::TAU * freq * t).sin() + 0.25 * (std::f64::consts::TAU * freq * 2.0 * t).sin();
         #[expect(clippy::cast_possible_truncation, reason = "kept inside i16")]
         samples.push((wave * attack * fade * 0.32 * f64::from(i16::MAX)) as i16);
      }
   }
   let data = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
   let mut out = Vec::with_capacity(44 + samples.len() * 2);
   out.extend_from_slice(b"RIFF");
   out.extend_from_slice(&(36 + data).to_le_bytes());
   out.extend_from_slice(b"WAVEfmt ");
   for part in [16u32.to_le_bytes().as_slice(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &RATE.to_le_bytes(), &(RATE * 2).to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes()] {
      out.extend_from_slice(part);
   }
   out.extend_from_slice(b"data");
   out.extend_from_slice(&data.to_le_bytes());
   for sample in samples {
      out.extend_from_slice(&sample.to_le_bytes());
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn first_sight_only_learns() {
      let mut cams = Cameras::default();
      cams.join(Some(10));
      assert_eq!(cams.update(1, Some(10), Some(false)), None);
      assert_eq!(cams.update(1, Some(10), Some(true)), Some(true));
      assert_eq!(cams.update(1, Some(10), Some(true)), None);
      assert_eq!(cams.update(1, Some(10), Some(false)), Some(false));
   }

   #[test]
   fn other_calls_are_ignored() {
      let mut cams = Cameras::default();
      assert_eq!(cams.update(1, Some(10), Some(true)), None);
      cams.join(Some(10));
      assert_eq!(cams.update(1, Some(11), Some(true)), None);
      cams.update(1, Some(10), Some(false));
      assert_eq!(cams.update(1, None, Some(true)), None);
      assert_eq!(cams.update(1, Some(10), Some(true)), None);
   }

   #[test]
   fn moving_call_forgets() {
      let mut cams = Cameras::default();
      cams.join(Some(10));
      cams.update(1, Some(10), Some(false));
      cams.join(Some(20));
      assert_eq!(cams.call(), Some(20));
      assert_eq!(cams.update(1, Some(20), Some(true)), None);
   }

   #[test]
   fn banner_text() {
      assert_eq!(text("Ana", true), "Ana turned their camera on");
      assert_eq!(text(" ", false), "Someone turned their camera off");
   }

   #[test]
   fn chimes() {
      let on = chime(true);
      assert_eq!(&on[..4], b"RIFF");
      assert_eq!(&on[8..12], b"WAVE");
      let size = u32::from_le_bytes([on[40], on[41], on[42], on[43]]) as usize;
      assert_eq!(size + 44, on.len());
      assert_ne!(on, chime(false));
      assert!(on.len() < 4 * 1024 * 1024);
   }

   #[test]
   fn volumes() {
      assert_eq!(volume(150.0), 100);
      assert_eq!(volume(-3.0), 0);
      assert_eq!(volume(f64::NAN), 0);
      assert_eq!(volume(59.6), 60);
   }
}
