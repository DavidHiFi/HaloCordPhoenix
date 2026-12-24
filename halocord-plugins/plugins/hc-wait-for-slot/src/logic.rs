//! When a queued channel frees up, and the sound that says so.

/// What a queued channel needs next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
   /// Still full, or not known yet: keep waiting.
   Keep,
   /// The channel no longer takes a queue (no limit, or gone): stop waiting.
   Clear,
   /// A spot is free.
   Open,
}

/// The step for a channel holding `count` people with room for `limit`.
#[must_use]
pub fn slot(limit: u64, count: usize) -> Slot {
   let count = u64::try_from(count).unwrap_or(u64::MAX);
   if limit == 0 {
      Slot::Clear
   } else if count < limit {
      Slot::Open
   } else {
      Slot::Keep
   }
}

/// Samples per second in the sound `wav` makes.
const RATE: u32 = 22_050;

/// A short two-note chime as a WAV file, played when a spot opens.
#[must_use]
pub fn wav() -> Vec<u8> {
   let notes: &[(f64, f64)] = &[(659.25, 0.12), (987.77, 0.28)];
   let mut samples = Vec::new();
   for &(freq, length) in notes {
      #[expect(
         clippy::cast_possible_truncation,
         reason = "under a second of samples"
      )]
      let count = (f64::from(RATE) * length) as usize;
      for i in 0..count {
         #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
         let (t, done) = (i as f64 / f64::from(RATE), i as f64 / count as f64);
         let attack = (t / 0.01).min(1.0);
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
   fn a_free_spot_opens_and_a_full_one_keeps() {
      assert_eq!(slot(2, 1), Slot::Open);
      assert_eq!(slot(2, 2), Slot::Keep);
      assert_eq!(slot(1, 5), Slot::Keep);
      assert_eq!(slot(0, 0), Slot::Clear);
   }

   #[test]
   fn the_chime_is_a_whole_wav() {
      let wav = wav();
      assert_eq!(&wav[0..4], b"RIFF");
      assert_eq!(&wav[8..16], b"WAVEfmt ");
      assert_eq!(&wav[36..40], b"data");
      let data = u32::from_le_bytes(wav[40..44].try_into().expect("four bytes"));
      assert_eq!(wav.len(), 44 + data as usize);
      assert!(data > 0);
   }
}
