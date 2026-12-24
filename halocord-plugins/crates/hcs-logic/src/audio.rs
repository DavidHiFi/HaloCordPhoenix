//! How long a sound file plays. The host plays one sound at a time and never says when it ends, so
//! a plugin that plays several in a row has to wait out each one.

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
   bytes.windows(needle.len()).position(|part| part == needle)
}

/// The length in milliseconds of a WAV, Ogg Vorbis or MP3 file, or `None` for anything else.
#[must_use]
pub fn duration_ms(bytes: &[u8]) -> Option<u64> {
   if bytes.starts_with(b"RIFF") {
      wav(bytes)
   } else if bytes.starts_with(b"OggS") {
      ogg(bytes)
   } else {
      mp3(bytes)
   }
}

fn wav(bytes: &[u8]) -> Option<u64> {
   if bytes.get(8..12)? != b"WAVE" {
      return None;
   }
   let mut at: usize = 12;
   let mut rate = 0;
   loop {
      let name = bytes.get(at..at.checked_add(4)?)?;
      let size = u32_at(bytes, at + 4)? as usize;
      let body = at + 8;
      if name == b"fmt " {
         // Bytes a second.
         rate = u64::from(u32_at(bytes, body + 8)?);
      } else if name == b"data" {
         // A streamed file may claim more than it holds.
         let held = size.min(bytes.len().saturating_sub(body)) as u64;
         return (held * 1000).checked_div(rate);
      }
      at = body.checked_add(size)?.checked_add(size % 2)?;
   }
}

fn ogg(bytes: &[u8]) -> Option<u64> {
   let head = find(bytes, b"\x01vorbis")?;
   let rate = u64::from(u32_at(bytes, head + 12)?);
   let last = bytes.windows(4).rposition(|part| part == b"OggS")?;
   let samples = u64::from_le_bytes(bytes.get(last + 6..last + 14)?.try_into().ok()?);
   samples.checked_mul(1000)?.checked_div(rate)
}

/// Kilobits a second of layer III, for MPEG 1 and for MPEG 2 and 2.5.
const BITRATES: [[u64; 15]; 2] = [
   [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
   [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

fn mp3(bytes: &[u8]) -> Option<u64> {
   let start = if bytes.starts_with(b"ID3") {
      let size = bytes.get(6..10)?;
      10 + size.iter().fold(0, |sum, part| (sum << 7) | usize::from(part & 0x7f))
   } else {
      0
   };
   let sound = bytes.get(start..)?;
   let at = sound.windows(4).position(|head| {
      head[0] == 0xff && head[1] & 0xe6 == 0xe2 && head[2] >> 4 != 0xf && head[2] >> 4 != 0 && head[2] & 0x0c != 0x0c
   })?;
   let head = sound.get(at..at + 4)?;
   let version = (head[1] >> 3) & 3;
   let first = version == 3;
   let kilobits = BITRATES[usize::from(!first)][usize::from(head[2] >> 4)];
   let rate = [44_100_u64, 48_000, 32_000][usize::from((head[2] >> 2) & 3)] / match version {
      3 => 1,
      2 => 2,
      _ => 4,
   };
   // A file of changing bitrate says how many frames it has near the start of its first one.
   let opening = sound.get(at..sound.len().min(at + 200))?;
   if let Some(tag) = find(opening, b"Xing").or_else(|| find(opening, b"Info"))
      && opening.get(tag + 7)? & 1 == 1
   {
      let frames = u64::from(u32::from_be_bytes(opening.get(tag + 8..tag + 12)?.try_into().ok()?));
      return Some(frames * if first { 1152 } else { 576 } * 1000 / rate);
   }
   Some((sound.len() - at) as u64 * 8 / kilobits)
}

#[cfg(test)]
mod tests {
   use super::duration_ms;

   #[test]
   fn wav_length_comes_from_its_byte_rate() {
      let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
      file.extend(8000_u32.to_le_bytes());
      file.extend(16_000_u32.to_le_bytes());
      file.extend([2, 0, 16, 0]);
      file.extend(b"data");
      file.extend(8000_u32.to_le_bytes());
      file.extend(vec![0; 8000]);
      assert_eq!(duration_ms(&file), Some(500));
   }

   #[test]
   fn ogg_length_comes_from_its_last_page() {
      let mut file = b"OggS\0\x02".to_vec();
      file.extend([0; 22]);
      file.extend(b"\x01vorbis\0\0\0\0\x02");
      file.extend(48_000_u32.to_le_bytes());
      file.extend(b"OggS\0\x04");
      file.extend(96_000_u64.to_le_bytes());
      assert_eq!(duration_ms(&file), Some(2000));
   }

   #[test]
   fn mp3_length_comes_from_its_bitrate_or_frame_count() {
      let mut steady = vec![0xff, 0xfb, 0x90, 0];
      steady.resize(16_000, 0);
      assert_eq!(duration_ms(&steady), Some(1000));
      let mut changing = vec![0xff, 0xfb, 0x90, 0];
      changing.resize(36, 0);
      changing.extend(b"Xing\0\0\0\x01\0\0\0\x64");
      changing.resize(16_000, 0);
      assert_eq!(duration_ms(&changing), Some(2612));
   }

   #[test]
   fn other_files_have_no_length() {
      assert_eq!(duration_ms(b"<html></html>"), None);
      assert_eq!(duration_ms(b"RIFF"), None);
      assert_eq!(duration_ms(b""), None);
   }
}
