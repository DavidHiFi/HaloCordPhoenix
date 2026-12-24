//! When Mute Alert speaks up, and its beep. Std only, so it tests on the host.

/// Louder than this on your own mic counts as talking.
pub const TALKING_DB: f32 = -45.0;
/// Frames in a row that must sound like talking, so a cough or a click does not count.
pub const FRAMES: u8 = 2;
const RATE: u32 = 48_000;

/// Counts frames of talking in a row.
#[derive(Default)]
pub struct Heard {
   run: u8,
}

impl Heard {
   /// Feeds one frame, true once enough frames in a row sounded like talking.
   pub fn frame(&mut self, talking: bool) -> bool {
      self.run = if talking { self.run.saturating_add(1) } else { 0 };
      self.run >= FRAMES
   }
}

/// The delay setting in ms, never under a second.
#[must_use]
pub fn delay_ms(seconds: f64) -> u64 {
   if !seconds.is_finite() {
      return 120_000;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a day")]
   let ms = (seconds.clamp(1.0, 86_400.0) * 1000.0) as u64;
   ms
}

/// Whether enough time passed since the last alert at `last`, where 0 means never.
#[must_use]
pub fn rested(last: u64, at: u64, delay: u64) -> bool {
   last == 0 || at.saturating_sub(last) >= delay
}

/// The volume setting as `play_sound` takes it.
#[must_use]
pub fn volume(percent: f64) -> u8 {
   if percent.is_finite() {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0 to 100")]
      let out = percent.clamp(0.0, 100.0) as u8;
      out
   } else {
      100
   }
}

/// Whether `bytes` starts like a WAV file.
#[must_use]
pub fn is_wav(bytes: &[u8]) -> bool {
   bytes.len() > 44 && bytes.len() <= 4 * 1024 * 1024 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

/// The original's alert: a 440 Hz sine for 0.2 seconds.
#[must_use]
pub fn beep() -> Vec<u8> {
   let count = RATE as usize / 5;
   let mut samples = Vec::with_capacity(count);
   for i in 0..count {
      #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
      let t = i as f64 / f64::from(RATE);
      // A few ms of fade at each end stops the click a hard edge makes.
      #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
      let edge = (t / 0.004).min((count - i) as f64 / f64::from(RATE) / 0.004).min(1.0);
      let wave = (std::f64::consts::TAU * 440.0 * t).sin();
      #[expect(clippy::cast_possible_truncation, reason = "kept inside i16")]
      samples.push((wave * edge * f64::from(i16::MAX)) as i16);
   }
   let data = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
   let mut out = Vec::with_capacity(44 + samples.len() * 2);
   out.extend_from_slice(b"RIFF");
   out.extend_from_slice(&(36 + data).to_le_bytes());
   out.extend_from_slice(b"WAVEfmt ");
   out.extend_from_slice(&16u32.to_le_bytes());
   out.extend_from_slice(&1u16.to_le_bytes());
   out.extend_from_slice(&1u16.to_le_bytes());
   out.extend_from_slice(&RATE.to_le_bytes());
   out.extend_from_slice(&(RATE * 2).to_le_bytes());
   out.extend_from_slice(&2u16.to_le_bytes());
   out.extend_from_slice(&16u16.to_le_bytes());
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
   fn needs_two_frames_in_a_row() {
      let mut heard = Heard::default();
      assert!(!heard.frame(true));
      assert!(heard.frame(true));
      assert!(!heard.frame(false));
      assert!(!heard.frame(true));
   }

   #[test]
   fn waits_between_alerts() {
      assert!(rested(0, 5, 120_000));
      assert!(!rested(1_000, 60_000, 120_000));
      assert!(rested(1_000, 121_000, 120_000));
      assert_eq!(delay_ms(120.0), 120_000);
      assert_eq!(delay_ms(0.0), 1_000);
      assert_eq!(delay_ms(f64::NAN), 120_000);
   }

   #[test]
   fn beep_is_a_short_wav() {
      let wav = beep();
      assert!(is_wav(&wav));
      assert_eq!(wav.len(), 44 + 48_000 / 5 * 2);
      assert!(!is_wav(b"ID3 not a wav"));
   }

   #[test]
   fn volume_clamps() {
      assert_eq!(volume(100.0), 100);
      assert_eq!(volume(150.0), 100);
      assert_eq!(volume(-1.0), 0);
   }
}
