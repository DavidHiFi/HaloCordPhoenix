//! Pure parts of AntiSnitch, tested on the host.

/// The ids in a setting: split on commas, spaces and newlines, blanks and
/// words that are not ids dropped, duplicates kept once.
#[must_use]
pub fn parse_ids(text: &str) -> Vec<u64> {
   let mut ids: Vec<u64> = Vec::new();
   for part in text.split(|ch: char| ch == ',' || ch.is_whitespace()) {
      if let Ok(id) = part.parse::<u64>()
         && !ids.contains(&id)
      {
         ids.push(id);
      }
   }
   ids
}

/// Two id lists joined without duplicates, settings first.
#[must_use]
pub fn merged(first: &[u64], second: &[u64]) -> Vec<u64> {
   let mut out = first.to_vec();
   for id in second {
      if !out.contains(id) {
         out.push(*id);
      }
   }
   out
}

/// Adds `id` when missing and drops it when present, saying which happened.
#[must_use]
pub fn toggled(list: &[u64], id: u64) -> (Vec<u64>, bool) {
   if list.contains(&id) {
      (list.iter().copied().filter(|each| *each != id).collect(), false)
   } else {
      let mut next = list.to_vec();
      next.push(id);
      (next, true)
   }
}

/// Whether an alert for `user` may show now, given the last one and the
/// quiet time between alerts for the same person.
#[must_use]
pub fn due(last: Option<u64>, now: u64, quiet_ms: u64) -> bool {
   last.is_none_or(|last| now.saturating_sub(last) >= quiet_ms)
}

/// The alarm volume as a percent, kept inside 0 to 100.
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

const RATE: u32 = 22_050;

/// A short two-tone alarm as a 16-bit mono WAV, for `play_sound`.
#[must_use]
pub fn alarm_wav() -> Vec<u8> {
   let notes: &[(f64, f64)] = &[(950.0, 0.14), (720.0, 0.14), (950.0, 0.22)];
   let mut samples = Vec::new();
   for &(freq, length) in notes {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "under a second of samples")]
      let count = (f64::from(RATE) * length) as usize;
      for i in 0..count {
         #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
         let (t, done) = (i as f64 / f64::from(RATE), i as f64 / count as f64);
         let attack = (t / 0.008).min(1.0);
         let fade = (1.0 - done).powi(2);
         let wave = (std::f64::consts::TAU * freq * t).sin();
         #[expect(clippy::cast_possible_truncation, reason = "kept inside i16")]
         samples.push((wave * attack * fade * 0.5 * f64::from(i16::MAX)) as i16);
      }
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
   fn parses_and_toggles_lists() {
      assert_eq!(parse_ids("1, 2\n3 x 2"), vec![1, 2, 3]);
      assert_eq!(merged(&[1, 2], &[2, 3]), vec![1, 2, 3]);
      assert_eq!(toggled(&[1], 2), (vec![1, 2], true));
      assert_eq!(toggled(&[1, 2], 1), (vec![2], false));
   }

   #[test]
   fn alert_throttle() {
      assert!(due(None, 1000, 15_000));
      assert!(!due(Some(1000), 10_000, 15_000));
      assert!(due(Some(1000), 16_000, 15_000));
   }

   #[test]
   fn volume_clamps() {
      assert_eq!(volume(100.0), 100);
      assert_eq!(volume(25.0), 25);
      assert_eq!(volume(250.0), 100);
      assert_eq!(volume(-5.0), 0);
      assert_eq!(volume(f64::NAN), 100);
   }

   #[test]
   fn alarm_is_a_wav() {
      let wav = alarm_wav();
      assert_eq!(&wav[0..4], b"RIFF");
      assert_eq!(&wav[8..12], b"WAVE");
      assert!(wav.len() > 44);
   }
}
