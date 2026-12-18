//! Turns the MP3 and Ogg Vorbis files plugins hand to `play-sound` into the
//! WAV files the OS plays.

use symphonia::core::{
   audio::SampleBuffer,
   codecs::DecoderOptions,
   errors::Error,
   formats::FormatOptions,
   io::{
      MediaSourceStream,
      MediaSourceStreamOptions,
   },
   meta::MetadataOptions,
   probe::Hint,
};

/// Bytes before the samples in the WAV `to_wav` makes.
const HEADER: usize = 44;

/// Whether `sound` starts like an MP3 (an ID3 tag or an MPEG audio frame) or
/// an Ogg file.
#[must_use]
pub fn is_compressed(sound: &[u8]) -> bool {
   sound.starts_with(b"ID3")
      || sound.starts_with(b"OggS")
      || matches!(sound, [0xff, second, ..] if second & 0xe0 == 0xe0)
}

/// Decodes `sound` to a 16-bit WAV of at most `wav::MOST` bytes, or `None`
/// when it is no MP3 or Ogg Vorbis file. A sound too long for that keeps one
/// channel, then is cut short.
#[must_use]
pub fn to_wav(sound: Vec<u8>) -> Option<Vec<u8>> {
   if sound.len() > crate::wav::MOST {
      return None;
   }
   let stream =
      MediaSourceStream::new(Box::new(std::io::Cursor::new(sound)), MediaSourceStreamOptions::default());
   let probed = symphonia::default::get_probe()
      .format(&Hint::new(), stream, &FormatOptions::default(), &MetadataOptions::default())
      .ok()?;
   let mut format = probed.format;
   let track = format.default_track()?;
   let id = track.id;
   let mut decoder =
      symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).ok()?;
   let room = (crate::wav::MOST - HEADER) / 2;
   let mut rate = 0;
   let mut channels = 0;
   let mut samples: Vec<i16> = Vec::new();
   // The stream's end, or a broken tail, ends it with what decoded so far.
   while let Ok(packet) = format.next_packet() {
      if packet.track_id() != id {
         continue;
      }
      let decoded = match decoder.decode(&packet) {
         Ok(decoded) => decoded,
         Err(Error::DecodeError(_)) => continue,
         Err(_) => break,
      };
      let spec = *decoded.spec();
      if channels == 0 {
         rate = spec.rate;
         channels = spec.channels.count();
      }
      if spec.rate != rate || spec.channels.count() != channels {
         break;
      }
      let mut buffer = SampleBuffer::<i16>::new(u64::try_from(decoded.capacity()).ok()?, spec);
      buffer.copy_interleaved_ref(decoded);
      samples.extend_from_slice(buffer.samples());
      if samples.len() >= room.saturating_mul(channels) {
         break;
      }
   }
   let (samples, channels) = fit(samples, channels, room)?;
   wav(&samples, rate, channels)
}

/// `samples` of `channels` interleaved channels cut to at most `room`
/// samples, folded to one channel first when they don't fit as they are.
fn fit(mut samples: Vec<i16>, mut channels: usize, room: usize) -> Option<(Vec<i16>, u16)> {
   if channels == 0 || samples.is_empty() {
      return None;
   }
   if samples.len() > room && channels > 1 {
      let count = i32::try_from(channels).ok()?;
      samples = samples
         .chunks_exact(channels)
         .map(|frame| {
            let sum: i32 = frame.iter().copied().map(i32::from).sum();
            i16::try_from(sum / count).unwrap_or(0)
         })
         .collect();
      channels = 1;
   }
   samples.truncate(room - room % channels);
   if samples.is_empty() {
      return None;
   }
   Some((samples, u16::try_from(channels).ok()?))
}

/// A PCM WAV file holding `samples`.
fn wav(samples: &[i16], rate: u32, channels: u16) -> Option<Vec<u8>> {
   let data = u32::try_from(samples.len().checked_mul(2)?).ok()?;
   let block = channels.checked_mul(2)?;
   let mut out = Vec::with_capacity(HEADER + samples.len() * 2);
   out.extend_from_slice(b"RIFF");
   out.extend_from_slice(&data.checked_add(36)?.to_le_bytes());
   out.extend_from_slice(b"WAVEfmt ");
   out.extend_from_slice(&16_u32.to_le_bytes());
   out.extend_from_slice(&1_u16.to_le_bytes());
   out.extend_from_slice(&channels.to_le_bytes());
   out.extend_from_slice(&rate.to_le_bytes());
   out.extend_from_slice(&rate.checked_mul(u32::from(block))?.to_le_bytes());
   out.extend_from_slice(&block.to_le_bytes());
   out.extend_from_slice(&16_u16.to_le_bytes());
   out.extend_from_slice(b"data");
   out.extend_from_slice(&data.to_le_bytes());
   for sample in samples {
      out.extend_from_slice(&sample.to_le_bytes());
   }
   Some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   const MP3: &[u8] = include_bytes!("../testdata/beep.mp3");
   const OGG: &[u8] = include_bytes!("../testdata/beep.ogg");

   /// The channel count, rate and seconds of a WAV `to_wav` made.
   fn shape(wav: &[u8]) -> (u16, u32, f64) {
      let channels = u16::from_le_bytes([wav[22], wav[23]]);
      let rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
      let samples = (wav.len() - HEADER) / 2;
      let samples = f64::from(u32::try_from(samples).expect("a short sound"));
      (channels, rate, samples / f64::from(rate) / f64::from(channels))
   }

   #[test]
   fn an_mp3_becomes_a_wav_the_os_plays() {
      assert!(is_compressed(MP3));
      let wav = to_wav(MP3.to_vec()).expect("decodes");
      assert!(crate::wav::check(&wav));
      let (channels, rate, seconds) = shape(&wav);
      assert_eq!((channels, rate), (1, 22_050));
      assert!((0.25..0.5).contains(&seconds), "{seconds} s");
      let mut quiet = wav;
      assert!(crate::wav::scale(&mut quiet, 50));
   }

   #[test]
   fn an_ogg_vorbis_file_becomes_a_wav_too() {
      assert!(is_compressed(OGG));
      let wav = to_wav(OGG.to_vec()).expect("decodes");
      assert!(crate::wav::check(&wav));
      let (channels, rate, seconds) = shape(&wav);
      assert_eq!((channels, rate), (1, 22_050));
      assert!((0.25..0.5).contains(&seconds), "{seconds} s");
   }

   #[test]
   fn other_bytes_are_no_sound() {
      assert!(!is_compressed(b"RIFF\0\0\0\0WAVE"));
      assert!(!is_compressed(b""));
      assert_eq!(to_wav(b"ID3 but nothing after it".to_vec()), None);
      assert_eq!(to_wav(Vec::new()), None);
   }

   #[test]
   fn a_long_sound_keeps_one_channel_then_is_cut() {
      let stereo: Vec<i16> = [100, 300].repeat(10);
      assert_eq!(fit(stereo.clone(), 2, 20), Some((stereo.clone(), 2)));
      assert_eq!(fit(stereo.clone(), 2, 12), Some((vec![200; 10], 1)));
      assert_eq!(fit(stereo, 2, 6), Some((vec![200; 6], 1)));
      assert_eq!(fit(vec![1, 2, 3], 1, 2), Some((vec![1, 2], 1)));
      assert_eq!(fit(Vec::new(), 2, 8), None);
   }
}
