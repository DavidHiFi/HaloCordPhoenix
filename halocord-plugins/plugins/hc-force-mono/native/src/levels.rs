//! Who each decoded stream belongs to, how stereo it is, and the mono mix.

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   fmt::Write as _,
};

/// One reading covers at least this long, or this many samples when the engine decodes a burst.
const READING_MS: u64 = 45;
const READING_SAMPLES: usize = 2160;
/// Readings kept for each stream: about two seconds.
const READINGS: usize = 40;
/// Packets remembered between arriving and being decoded.
const PACKETS: usize = 512;
/// A stream silent this long is forgotten.
const STALE_MS: u64 = 30_000;
/// Silence packets are all alike, so shorter ones say nothing about who sent them.
const SHORTEST: usize = 9;

/// Whose stream a packet belongs to. `ids` are the packet's two 32 bit header values: the stream's
/// SSRC, which voice and screen share differ in, and the RTP time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Source {
   pub user: u64,
   pub ids:  [u32; 2],
}

#[derive(Default)]
struct Sum {
   left:   f64,
   right:  f64,
   mid:    f64,
   side:   f64,
   frames: usize,
   since:  u64,
}

struct Stream {
   source:   Source,
   heard:    u64,
   sum:      Sum,
   /// When, and the left, right, mid and side loudness from 0 to 1.
   readings: VecDeque<(u64, [f64; 4])>,
}

#[derive(Default)]
pub struct Levels {
   packets:      VecDeque<(u64, Source)>,
   /// Who each jitter buffer last took a packet for.
   buffers:      HashMap<usize, Source>,
   streams:      HashMap<usize, Stream>,
   pub inserted: u64,
   pub decoded:  u64,
   pub matched:  u64,
}

/// FNV-1a over the packet's first bytes and its length.
fn fingerprint(packet: &[u8]) -> u64 {
   let head = &packet[..packet.len().min(64)];
   head
      .iter()
      .chain(&packet.len().to_le_bytes())
      .fold(0xCBF2_9CE4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3))
}

/// Both channels become their average.
pub fn to_mono(pcm: &mut [i16]) {
   for frame in pcm.as_chunks_mut::<2>().0 {
      *frame = [i16::midpoint(frame[0], frame[1]); 2];
   }
}

impl Levels {
   /// A packet entering jitter buffer `buffer`. `source` is missing when the engine tries a
   /// packet it put aside again; the buffer's last one stands in.
   pub fn insert(&mut self, buffer: usize, source: Option<Source>, packet: &[u8]) {
      self.inserted += 1;
      let Some(source) = source.or_else(|| self.buffers.get(&buffer).copied()) else {
         return;
      };
      if self.buffers.len() > 256 {
         self.buffers.clear();
      }
      self.buffers.insert(buffer, source);
      if packet.len() < SHORTEST {
         return;
      }
      if self.packets.len() == PACKETS {
         self.packets.pop_front();
      }
      self.packets.push_back((fingerprint(packet), source));
   }

   /// Interleaved stereo out of `decoder`. `packet` is missing for a lost one.
   pub fn decode(&mut self, decoder: usize, packet: Option<&[u8]>, pcm: &[i16], now: u64) {
      self.decoded += 1;
      let source = packet.filter(|packet| packet.len() >= SHORTEST).and_then(|packet| {
         let wanted = fingerprint(packet);
         self.packets.iter().rev().find(|(hash, _)| *hash == wanted).map(|(_, source)| *source)
      });
      self.matched += u64::from(source.is_some());
      if !self.streams.contains_key(&decoder) {
         let Some(source) = source else {
            return;
         };
         self.streams.retain(|_, stream| now.saturating_sub(stream.heard) < STALE_MS);
         let fresh = Stream { source, heard: now, sum: Sum::default(), readings: VecDeque::new() };
         self.streams.insert(decoder, fresh);
      }
      let Some(stream) = self.streams.get_mut(&decoder) else {
         return;
      };
      if let Some(source) = source {
         // A freed decoder's address can come back for someone else.
         if source.user != stream.source.user {
            stream.readings.clear();
            stream.sum = Sum::default();
         }
         stream.source = source;
      }
      // A pause ends the reading rather than stretching it.
      if stream.sum.frames == 0 || now.saturating_sub(stream.heard) > READING_MS * 4 {
         stream.sum = Sum { since: now, ..Sum::default() };
      }
      stream.heard = now;
      for frame in pcm.as_chunks::<2>().0 {
         let (left, right) = (f64::from(frame[0]) / 32768.0, f64::from(frame[1]) / 32768.0);
         let (mid, side) = (f64::midpoint(left, right), (left - right) / 2.0);
         stream.sum.left += left * left;
         stream.sum.right += right * right;
         stream.sum.mid += mid * mid;
         stream.sum.side += side * side;
      }
      stream.sum.frames += pcm.len() / 2;
      if now.saturating_sub(stream.sum.since) >= READING_MS || stream.sum.frames >= READING_SAMPLES {
         let sum = std::mem::take(&mut stream.sum);
         if stream.readings.len() == READINGS {
            stream.readings.pop_front();
         }
         let loudness = [sum.left, sum.right, sum.mid, sum.side].map(|total| (total / sum.frames as f64).sqrt());
         stream.readings.push_back((now, loudness));
      }
   }

   /// One line for each stream with readings after `since`:
   /// `user id id time,left,right,mid,side time,…`, loudness in 1/100000ths.
   pub fn report(&self, since: u64) -> String {
      let mut text = String::new();
      for stream in self.streams.values() {
         if stream.readings.back().is_none_or(|(at, _)| *at <= since) {
            continue;
         }
         let Source { user, ids: [a, b] } = stream.source;
         let _ = write!(text, "\n{user} {a} {b}");
         for (at, loudness) in stream.readings.iter().filter(|(at, _)| *at > since) {
            let [left, right, mid, side] = loudness.map(|value| (value * 100_000.0).round() as u32);
            let _ = write!(text, " {at},{left},{right},{mid},{side}");
         }
      }
      text
   }

   pub fn forget(&mut self) {
      *self = Self::default();
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const ANNA: Source = Source { user: 111, ids: [1, 960] };
   const BEN: Source = Source { user: 222, ids: [2, 960] };

   fn packet(seed: u8) -> Vec<u8> {
      (0..80).map(|byte| byte ^ seed).collect()
   }

   fn frame(left: i16, right: i16) -> Vec<i16> {
      [left, right].repeat(960)
   }

   #[test]
   fn mono_is_the_average_without_overflow() {
      let mut pcm = [32767, 32767, -32768, -32768, 1000, 0];
      to_mono(&mut pcm);
      assert_eq!(pcm, [32767, 32767, -32768, -32768, 500, 500]);
   }

   #[test]
   fn a_packet_names_its_decoder_and_loss_keeps_the_name() {
      let mut levels = Levels::default();
      levels.insert(7, Some(ANNA), &packet(1));
      levels.insert(8, Some(BEN), &packet(2));
      levels.decode(70, Some(&packet(1)), &frame(16384, 0), 100);
      levels.decode(70, None, &frame(16384, 0), 150);
      assert_eq!(levels.report(0), "\n111 1 960 150,50000,0,25000,25000");
      assert_eq!(levels.report(150), "");
   }

   #[test]
   fn a_retried_packet_takes_its_buffers_last_user() {
      let mut levels = Levels::default();
      levels.insert(7, None, &packet(9));
      assert!(levels.packets.is_empty());
      levels.insert(7, Some(ANNA), &packet(1));
      levels.insert(7, None, &packet(2));
      assert_eq!(levels.packets.back().unwrap().1, ANNA);
   }

   #[test]
   fn silence_packets_never_name_anyone() {
      let mut levels = Levels::default();
      levels.insert(7, Some(ANNA), &[0xF8, 0xFF, 0xFE]);
      levels.decode(70, Some(&[0xF8, 0xFF, 0xFE]), &frame(5, 5), 100);
      assert!(levels.streams.is_empty());
   }

   #[test]
   fn a_reused_decoder_drops_the_last_persons_readings() {
      let mut levels = Levels::default();
      levels.insert(7, Some(ANNA), &packet(1));
      levels.insert(8, Some(BEN), &packet(2));
      levels.decode(70, Some(&packet(1)), &frame(100, 0), 100);
      levels.decode(70, Some(&packet(1)), &frame(100, 0), 150);
      levels.decode(70, Some(&packet(2)), &frame(100, 100), 170);
      assert_eq!(levels.report(0), "");
   }

   #[test]
   fn a_burst_still_gives_readings() {
      let mut levels = Levels::default();
      levels.insert(7, Some(ANNA), &packet(1));
      for _ in 0..3 {
         levels.decode(70, Some(&packet(1)), &frame(3277, 3277), 100);
      }
      assert_eq!(levels.report(0), "\n111 1 960 100,10001,10001,10001,0");
   }
}
