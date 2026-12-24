//! Jumpscare's dice and sound length. Std only, so it tests on the host.

/// How long the picture stays without a sound.
pub const SILENT_MS: u32 = 3_000;

/// One roll of a one-in-`chance` die, seeded from the clock.
#[must_use]
pub fn roll(seed: u64, chance: f64) -> bool {
   if !chance.is_finite() || chance <= 1.0 {
      return chance.is_finite() && chance > 0.0;
   }
   // splitmix64 spreads close clock readings over the whole range.
   let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
   x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
   x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
   x ^= x >> 31;
   #[expect(clippy::cast_precision_loss, reason = "a die roll needs no more")]
   let unit = (x >> 11) as f64 / (1u64 << 53) as f64;
   unit < 1.0 / chance
}

/// Whether `bytes` starts like a WAV file `play_sound` can take.
#[must_use]
pub fn is_wav(bytes: &[u8]) -> bool {
   bytes.len() > 44 && bytes.len() <= 4 * 1024 * 1024 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

/// How long a WAV plays, from its byte rate and data size, kept between 1 and 30 seconds.
#[must_use]
pub fn length_ms(wav: &[u8]) -> u32 {
   let word = |at: usize| wav.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
   let Some(rate) = word(28).filter(|rate| *rate > 0) else {
      return SILENT_MS;
   };
   let data = u32::try_from(wav.len().saturating_sub(44)).unwrap_or(u32::MAX);
   let ms = u64::from(data) * 1000 / u64::from(rate);
   u32::try_from(ms.clamp(1_000, 30_000)).unwrap_or(30_000)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn about_one_in_chance() {
      let hits = (0..100_000u64).filter(|seed| roll(*seed, 100.0)).count();
      assert!((700..1300).contains(&hits), "{hits}");
      assert!(roll(5, 1.0));
      assert!(!roll(5, 0.0));
      assert!(!roll(5, f64::NAN));
   }

   #[test]
   fn sound_length() {
      let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
      wav.resize(44, 0);
      wav[28..32].copy_from_slice(&96_000u32.to_le_bytes());
      wav.resize(44 + 96_000 * 2, 0);
      assert!(is_wav(&wav));
      assert_eq!(length_ms(&wav), 2_000);
      assert_eq!(length_ms(b"short"), SILENT_MS);
   }
}
