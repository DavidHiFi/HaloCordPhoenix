//! Turning message text into an Animalese WAV, as Equicord's Animalese does:
//! each letter gets its own recorded sound (sound01 is a, sound27 is sh,
//! sound28 is th, sound30 is the ,/? sound), pitched a little at random and
//! laid out on a fixed slot per letter. Sounds arrive as WAV files from
//! Equibored; they are decoded here and brought to one sample rate.

/// The sample rate every sound is brought to and the yap is written at.
pub const RATE: u32 = 22_050;
/// How many letter sounds there are (01 to 30).
pub const SOUNDS: usize = 30;
/// Seconds of output laid out for each letter at speed 1.
const SLOT: f64 = 0.09;
/// Seconds in the made buffer per sound, as the original plans it.
const EACH: f64 = 0.1;

/// The sound numbers a piece of text yaps, in order: 1 to 26 for a to z,
/// 27 for sh, 28 for th and 30 for , and ?. A letter repeated right after
/// itself is skipped, like the original.
#[must_use]
pub fn sounds_for(text: &str) -> Vec<u8> {
   let letters: Vec<char> = text.to_lowercase().chars().collect();
   let mut sounds = Vec::new();
   let mut at = 0;
   while at < letters.len() {
      let letter = letters[at];
      if letter == 's' && letters.get(at + 1) == Some(&'h') {
         sounds.push(27);
         at += 2;
         continue;
      }
      if letter == 't' && letters.get(at + 1) == Some(&'h') {
         sounds.push(28);
         at += 2;
         continue;
      }
      if letter == 'h' && matches!(letters.get(at.wrapping_sub(1)), Some('s' | 't')) && at > 0 {
         at += 1;
         continue;
      }
      if letter == ',' || letter == '?' {
         sounds.push(30);
      } else if at > 0 && letters[at - 1] == letter {
         // A doubled letter yaps once.
      } else if letter.is_ascii_alphabetic() {
         sounds.push((letter as u8).wrapping_sub(b'a') + 1);
      }
      at += 1;
   }
   sounds
}

/// Whether the text holds a web link, which the original leaves silent.
#[must_use]
pub fn has_url(text: &str) -> bool {
   ["http://", "https://"].iter().any(|head| text.contains(head))
}

/// Whether a message is short enough to yap: the limit setting, or 100
/// letters when it is 0, as the original falls back.
#[must_use]
pub fn speakable(content: &str, limit: f64) -> bool {
   let limit = if limit > 0.0 { limit } else { 100.0 };
   !content.is_empty() && (content.chars().count() as f64) <= limit
}

/// A decoded WAV: its sample rate and mono samples in -1.0 to 1.0.
#[derive(Debug, PartialEq)]
pub struct Wav {
   pub rate:    u32,
   pub samples: Vec<f32>,
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
   Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes([
      *bytes.get(at)?,
      *bytes.get(at + 1)?,
      *bytes.get(at + 2)?,
      *bytes.get(at + 3)?,
   ]))
}

/// Reads a WAV file of integer or float samples, any channel count (mixed
/// down to mono), or none when the bytes are not a WAV it can read.
#[must_use]
pub fn decode(bytes: &[u8]) -> Option<Wav> {
   if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
      return None;
   }
   let (mut format, mut channels, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
   let mut data: &[u8] = &[];
   let mut at = 12;
   while at + 8 <= bytes.len() {
      let size = le32(bytes, at + 4)? as usize;
      let body = bytes.get(at + 8..at + 8 + size)?;
      match bytes.get(at..at + 4)? {
         b"fmt " => {
            format = le16(body, 0)?;
            channels = le16(body, 2)?;
            rate = le32(body, 4)?;
            bits = le16(body, 14)?;
         },
         b"data" => data = body,
         _ => {},
      }
      at += 8 + size + (size % 2);
   }
   if rate == 0 || channels == 0 || data.is_empty() {
      return None;
   }
   let channels = channels as usize;
   let width = match (format, bits) {
      (1, 8) => 1,
      (1, 16) => 2,
      (1, 24) => 3,
      (1, 32) | (3, 32) => 4,
      (3, 64) => 8,
      _ => return None,
   };
   let frame = channels * width;
   let mut samples = Vec::with_capacity(data.len() / frame);
   for chunk in data.chunks_exact(frame) {
      let mut sum = 0.0f32;
      for part in chunk.chunks_exact(width) {
         sum += match (format, width) {
            (1, 1) => f32::from(part[0].wrapping_sub(128)) / 128.0,
            (1, 2) => f32::from(i16::from_le_bytes([part[0], part[1]])) / 32_768.0,
            (1, 3) => {
               let value = i32::from(part[0]) | (i32::from(part[1]) << 8) | (i32::from(part[2]) << 16);
               let value = if value & 0x80_00_00 != 0 { value - (1 << 24) } else { value };
               value as f32 / 8_388_608.0
            },
            (1, 4) => i32::from_le_bytes([part[0], part[1], part[2], part[3]]) as f32 / 2_147_483_648.0,
            (3, 4) => f32::from_le_bytes([part[0], part[1], part[2], part[3]]),
            _ => f64::from_le_bytes([part[0], part[1], part[2], part[3], part[4], part[5], part[6], part[7]]) as f32,
         };
      }
      samples.push(sum / channels as f32);
   }
   Some(Wav { rate, samples })
}

/// Brings decoded samples to `RATE` by linear interpolation.
#[must_use]
pub fn normalize(wav: &Wav) -> Vec<f32> {
   if wav.rate == RATE || wav.samples.is_empty() {
      return wav.samples.clone();
   }
   let ratio = f64::from(wav.rate) / f64::from(RATE);
   #[expect(clippy::cast_possible_truncation, reason = "short sounds")]
   let count = (wav.samples.len() as f64 / ratio) as usize;
   let mut out = Vec::with_capacity(count);
   for at in 0..count {
      let point = at as f64 * ratio;
      #[expect(clippy::cast_possible_truncation, reason = "inside the samples")]
      let base = point as usize;
      let next = wav.samples.get(base + 1).copied().unwrap_or(0.0);
      let frac = (point - base as f64) as f32;
      out.push(wav.samples[base] * (1.0 - frac) + next * frac);
   }
   out
}

/// Yaps `text` into mono samples at `RATE` from the letter sounds (indexed
/// by sound number minus one, none when a sound failed to load), pitching
/// each letter a little at random from `seed`. None when nothing yaps.
#[must_use]
pub fn render(text: &str, sounds: &[Option<Vec<f32>>], speed: f64, pitch: f64, seed: u64) -> Option<Vec<f32>> {
   let wanted = sounds_for(text);
   if wanted.is_empty() {
      return None;
   }
   #[expect(clippy::cast_possible_truncation, reason = "0.1 seconds a letter")]
   let frames = (f64::from(RATE) * EACH * wanted.len() as f64) as usize;
   let mut out = vec![0.0f32; frames.max(1)];
   let slot = (f64::from(RATE) * (SLOT / speed.max(0.05))) as usize;
   let mut state = seed | 1;
   let mut random = move || {
      state ^= state << 13;
      state ^= state >> 7;
      state ^= state << 17;
      (state >> 11) as f64 / (1u64 << 53) as f64
   };
   let question = text.trim_end().ends_with('?');
   for (index, &number) in wanted.iter().enumerate() {
      let Some(Some(sound)) = sounds.get(number as usize - 1) else {
         continue;
      };
      let mut shift = 2.8 * pitch + random() * 0.15;
      if question && index * 5 >= wanted.len() * 4 {
         let progress = (index as f64 - wanted.len() as f64 * 0.8) / (wanted.len() as f64 * 0.2).max(1.0);
         shift += progress * 0.1 + 0.1;
      }
      #[expect(clippy::cast_possible_truncation, reason = "divisor near 3")]
      let count = (sound.len() as f64 / shift.max(0.1)) as usize;
      let start = index * slot;
      for at in 0..count {
         let from = (at as f64 * shift) as usize;
         if let Some(&sample) = sound.get(from)
            && let Some(place) = out.get_mut(start + at)
         {
            *place = sample;
         }
      }
   }
   Some(out)
}

/// Writes samples as a 16-bit mono WAV at `RATE`.
#[must_use]
pub fn encode(samples: &[f32]) -> Vec<u8> {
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
   for &sample in samples {
      let clamped = sample.clamp(-1.0, 1.0);
      #[expect(clippy::cast_possible_truncation, reason = "clamped to i16 range")]
      out.extend_from_slice(&((clamped * f32::from(i16::MAX)) as i16).to_le_bytes());
   }
   out
}

/// A volume setting from 0.0 to 1.0 as the percent `play-sound` takes.
#[must_use]
pub fn volume_percent(volume: f64) -> u8 {
   saturating_percent(volume * 100.0)
}

fn saturating_percent(value: f64) -> u8 {
   if !value.is_finite() || value <= 0.0 {
      0
   } else {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 100")]
      let percent = value.round().clamp(0.0, 100.0) as u8;
      percent
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn letters() {
      assert_eq!(sounds_for("hello"), [8, 5, 12, 15]);
      assert_eq!(sounds_for("sh"), [27]);
      assert_eq!(sounds_for("the"), [28, 5]);
      assert_eq!(sounds_for("a?"), [1, 30]);
      assert_eq!(sounds_for("aa"), [1]);
      assert_eq!(sounds_for("123"), []);
   }

   #[test]
   fn silent_rules() {
      assert!(has_url("see https://example.com now"));
      assert!(!has_url("no links here"));
      assert!(speakable("short", 50.0));
      assert!(!speakable("way too long for this", 5.0));
      assert!(speakable("anything", 0.0));
      assert!(!speakable("", 50.0));
   }

   fn wav16(rate: u32, frames: &[(i16, i16)]) -> Vec<u8> {
      let mut bytes = Vec::new();
      bytes.extend_from_slice(b"RIFF");
      bytes.extend_from_slice(&u32::try_from(36 + frames.len() * 4).unwrap_or(0).to_le_bytes());
      bytes.extend_from_slice(b"WAVEfmt ");
      bytes.extend_from_slice(&16u32.to_le_bytes());
      bytes.extend_from_slice(&1u16.to_le_bytes());
      bytes.extend_from_slice(&2u16.to_le_bytes());
      bytes.extend_from_slice(&rate.to_le_bytes());
      bytes.extend_from_slice(&(rate * 4).to_le_bytes());
      bytes.extend_from_slice(&4u16.to_le_bytes());
      bytes.extend_from_slice(&16u16.to_le_bytes());
      bytes.extend_from_slice(b"data");
      bytes.extend_from_slice(&u32::try_from(frames.len() * 4).unwrap_or(0).to_le_bytes());
      for &(left, right) in frames {
         bytes.extend_from_slice(&left.to_le_bytes());
         bytes.extend_from_slice(&right.to_le_bytes());
      }
      bytes
   }

   #[test]
   fn decode_stereo() {
      let wav = decode(&wav16(44_100, &[(16_384, 0), (-16_384, 16_384)])).expect("a WAV");
      assert_eq!(wav.rate, 44_100);
      assert_eq!(wav.samples.len(), 2);
      assert!((wav.samples[0] - 0.25).abs() < 0.001);
      assert!((wav.samples[1] - 0.0).abs() < 0.001);
      assert!(decode(b"not a wav").is_none());
   }

   #[test]
   fn yap_layout() {
      let mut sounds: Vec<Option<Vec<f32>>> = vec![None; SOUNDS];
      sounds[0] = Some(vec![0.5; 300]);
      sounds[1] = Some(vec![0.25; 300]);
      let samples = render("ab", &sounds, 1.0, 1.0, 7).expect("yaps");
      assert_eq!(samples.len(), 4410);
      assert_eq!(samples[0], 0.5);
      let slot = 1984;
      assert_eq!(samples[slot], 0.25);
      assert!(render("123", &sounds, 1.0, 1.0, 7).is_none());
      let bytes = encode(&samples);
      assert_eq!(&bytes[0..4], b"RIFF");
      assert_eq!(bytes.len(), 44 + 4410 * 2);
   }

   #[test]
   fn volume() {
      assert_eq!(volume_percent(0.5), 50);
      assert_eq!(volume_percent(2.0), 100);
      assert_eq!(volume_percent(-1.0), 0);
      assert_eq!(volume_percent(0.0), 0);
   }
}
