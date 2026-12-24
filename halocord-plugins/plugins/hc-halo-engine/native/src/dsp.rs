//! HaloAudio's sound, ported from HaloCord Yapfast's `halocord/audio.rs` as an idea, for Phoenix's
//! frames: the microphone's sixteen-band equalizer (HaloAudio's bands and presets, one shared Q),
//! its Freeverb room and its silence switch, run on a copy of each float frame before the voice
//! encoder sees it; and the call voices' gain, pan and Force Mono on the 16-bit frames each
//! remote voice's decoder writes.
//!
//! Nothing here allocates once built, and a neutral setting never touches a sample.

/// The rate Discord's voice runs at.
pub const RATE: f64 = 48_000.0;

/// The equalizer's bands, in Hz, as HaloAudio's sixteen.
pub const EQ_FREQUENCIES: [f64; 16] = [
   25.0, 40.0, 63.0, 100.0, 160.0, 250.0, 400.0, 630.0, 1000.0, 1600.0, 2500.0, 4000.0, 6300.0,
   10000.0, 12500.0, 16000.0,
];

/// HaloAudio's presets in dB per band: Flat, Bass, Treble, Warm, Podcast, V-Shape, Telephone.
pub const PRESETS: [[f32; 16]; 7] = [
   [0.0; 16],
   [4.0, 3.5, 3.0, 2.5, 2.0, 1.5, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
   [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5],
   [2.5, 2.0, 1.5, 0.5, -0.5, -0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.0, 2.0],
   [-2.0, -2.0, -1.5, -1.0, 0.0, 0.5, 1.0, 1.5, 1.5, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
   [3.0, 3.0, 2.5, 1.5, 0.0, -1.0, -1.5, -1.0, 0.0, 1.0, 1.5, 2.0, 2.5, 3.0, 3.0, 3.0],
   [-6.0, -6.0, -4.0, -2.0, 0.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.0, -2.0, -4.0, -6.0, -6.0, -6.0],
];

/// The most a call voice is raised: 1000%.
pub const MOST_GAIN: f32 = 10.0;

/// What the microphone goes through: the equalizer, then the room; or silence while off.
#[derive(Clone, Debug, PartialEq)]
pub struct MicFx {
   /// Each band's gain in dB (-12 to 12), or `None` with the equalizer off.
   pub eq:             Option<[f32; 16]>,
   /// Every band's width.
   pub q:              f32,
   /// How much room: 0 none, 1 the most (85% wet).
   pub reverb:         f32,
   /// The room's size, as its tail's time to fall 60 dB, in seconds.
   pub reverb_seconds: f32,
   /// A lowpass on the tail, in Hz.
   pub reverb_tone:    f32,
   /// Sends silence; Discord still shows the account unmuted.
   pub off:            bool,
}

impl Default for MicFx {
   fn default() -> Self {
      Self {
         eq:             None,
         q:              1.0,
         reverb:         0.0,
         reverb_seconds: 2.0,
         reverb_tone:    7000.0,
         off:            false,
      }
   }
}

impl MicFx {
   /// Whether it changes anything at all.
   #[must_use]
   pub fn changes(&self) -> bool {
      self.off || self.reverb > 0.0 || self.eq.is_some_and(|bands| bands.iter().any(|gain| *gain != 0.0))
   }
}

/// One peaking band, RBJ's cookbook filter, direct form I, in f64 so the 25 Hz band stays clean.
#[derive(Clone, Copy, Debug, Default)]
struct Peak {
   b: [f64; 3],
   a: [f64; 2],
   x: [f64; 2],
   y: [f64; 2],
}

impl Peak {
   fn new(frequency: f64, gain_db: f64, q: f64) -> Self {
      let a = 10_f64.powf(gain_db / 40.0);
      let w = std::f64::consts::TAU * frequency.min(RATE * 0.45) / RATE;
      let alpha = w.sin() / (2.0 * q);
      let cos = w.cos();
      let a0 = 1.0 + alpha / a;
      Self {
         b: [(1.0 + alpha * a) / a0, -2.0 * cos / a0, (1.0 - alpha * a) / a0],
         a: [-2.0 * cos / a0, (1.0 - alpha / a) / a0],
         ..Self::default()
      }
   }

   fn run(&mut self, x: f64) -> f64 {
      let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
         - self.a[0] * self.y[0]
         - self.a[1] * self.y[1];
      if !y.is_finite() {
         // Never keep a bad value in the filter's memory: start the band over.
         self.x = [0.0; 2];
         self.y = [0.0; 2];
         return 0.0;
      }
      self.x = [x, self.x[0]];
      // Denormals would slow the audio thread once the voice stops.
      self.y = [if y.abs() < 1e-30 { 0.0 } else { y }, self.y[0]];
      self.y[0]
   }
}

/// A comb with a one-pole lowpass in its loop, as Freeverb's.
struct Comb {
   line:     Box<[f32]>,
   at:       usize,
   feedback: f32,
   damp:     f32,
   low:      f32,
}

impl Comb {
   fn new(length: usize, seconds: f32, damp: f32) -> Self {
      #[expect(clippy::cast_precision_loss, reason = "a delay of a few thousand samples")]
      let samples = length as f32;
      Self {
         line: vec![0.0; length.max(1)].into_boxed_slice(),
         at: 0,
         // Falls 60 dB in `seconds` at this delay.
         feedback: 10_f32.powf(-3.0 * samples / (48_000.0 * seconds.max(0.05))),
         damp,
         low: 0.0,
      }
   }

   fn run(&mut self, x: f32) -> f32 {
      let Some(out) = self.line.get(self.at).copied() else {
         return 0.0;
      };
      self.low = out + (self.low - out) * self.damp;
      if self.low.abs() < 1e-30 {
         self.low = 0.0;
      }
      if let Some(slot) = self.line.get_mut(self.at) {
         *slot = x + self.low * self.feedback;
      }
      self.at = (self.at + 1) % self.line.len();
      out
   }
}

struct Allpass {
   line: Box<[f32]>,
   at:   usize,
}

impl Allpass {
   fn run(&mut self, x: f32) -> f32 {
      let Some(held) = self.line.get(self.at).copied() else {
         return x;
      };
      if let Some(slot) = self.line.get_mut(self.at) {
         *slot = x + held * 0.5;
      }
      self.at = (self.at + 1) % self.line.len();
      held - x
   }
}

/// Freeverb's delays in samples at 44.1 kHz, the right side's spread, and 12 ms before the room.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
const PRE_DELAY: usize = 576;

/// A stereo room, Freeverb's: eight combs and four allpasses a side.
struct Room {
   wet:       f32,
   pre:       Box<[[f32; 2]]>,
   pre_at:    usize,
   combs:     [Vec<Comb>; 2],
   allpasses: [Vec<Allpass>; 2],
}

impl Room {
   fn new(fx: &MicFx) -> Self {
      let scale = |samples: usize| samples * 48_000 / 44_100;
      #[expect(clippy::cast_possible_truncation, reason = "a coefficient")]
      let damp = (-std::f64::consts::TAU * f64::from(fx.reverb_tone.clamp(1500.0, 16_000.0)) / RATE).exp() as f32;
      let side = |spread: usize| {
         (
            COMBS
               .iter()
               .map(|length| Comb::new(scale(length + spread), fx.reverb_seconds.clamp(0.2, 6.0), damp))
               .collect::<Vec<_>>(),
            ALLPASSES
               .iter()
               .map(|length| Allpass {
                  line: vec![0.0; scale(length + spread)].into_boxed_slice(),
                  at:   0,
               })
               .collect::<Vec<_>>(),
         )
      };
      let (left_combs, left_allpasses) = side(0);
      let (right_combs, right_allpasses) = side(SPREAD);
      Self {
         wet:       fx.reverb.clamp(0.0, 1.0) * 0.85,
         pre:       vec![[0.0; 2]; PRE_DELAY].into_boxed_slice(),
         pre_at:    0,
         combs:     [left_combs, right_combs],
         allpasses: [left_allpasses, right_allpasses],
      }
   }

   fn run(&mut self, left: f32, right: f32) -> (f32, f32) {
      let [delayed_left, delayed_right] = self.pre.get(self.pre_at).copied().unwrap_or_default();
      if let Some(slot) = self.pre.get_mut(self.pre_at) {
         *slot = [left, right];
      }
      self.pre_at = (self.pre_at + 1) % self.pre.len();
      // Freeverb feeds both sides the sum, quietly.
      let input = (delayed_left + delayed_right) * 0.015;
      let mut out = [0.0_f32; 2];
      for ((value, combs), allpasses) in out.iter_mut().zip(&mut self.combs).zip(&mut self.allpasses) {
         let mut sum = 0.0;
         for comb in combs.iter_mut() {
            sum += comb.run(input);
         }
         for allpass in allpasses.iter_mut() {
            sum = allpass.run(sum);
         }
         *value = sum;
      }
      // The dry voice stays whole; the room comes on top.
      (left + out[0] * self.wet * 3.0, right + out[1] * self.wet * 3.0)
   }
}

/// The microphone's effects, built off the audio thread and run frame by frame on it.
pub struct MicChain {
   off:   bool,
   /// Each band's filter for the left (or only) and right channel.
   bands: Vec<[Peak; 2]>,
   room:  Option<Room>,
}

impl MicChain {
   /// Builds the chain `fx` asks for (allocates the room's lines).
   #[must_use]
   pub fn new(fx: &MicFx) -> Self {
      let q = f64::from(fx.q.clamp(0.3, 6.0));
      let bands = fx
         .eq
         .map(|gains| {
            EQ_FREQUENCIES
               .iter()
               .zip(gains)
               .filter(|(_, gain)| *gain != 0.0)
               .map(|(frequency, gain)| [Peak::new(*frequency, f64::from(gain.clamp(-12.0, 12.0)), q); 2])
               .collect()
         })
         .unwrap_or_default();
      Self {
         off: fx.off,
         bands,
         room: (fx.reverb > 0.0).then(|| Room::new(fx)),
      }
   }

   /// A chain that changes nothing: the encoder gets Discord's own frame.
   #[must_use]
   pub fn is_neutral(&self) -> bool {
      !self.off && self.bands.is_empty() && self.room.is_none()
   }

   /// Runs the chain over `frame`, interleaved floats of `channels` (1 or 2) at Opus's scale
   /// (full scale 1.0). Leaves the frame as it is when neutral; otherwise keeps every sample
   /// finite and within full scale.
   pub fn run(&mut self, frame: &mut [f32], channels: usize) {
      if self.is_neutral() {
         return;
      }
      if self.off {
         frame.fill(0.0);
         return;
      }
      let channels = channels.clamp(1, 2);
      // What goes into the filters and the room is finite and within full scale, so nothing bad
      // stays in their memory.
      let clean = |value: f32| if value.is_finite() { value.clamp(-1.0, 1.0) } else { 0.0 };
      for slot in frame.chunks_mut(channels) {
         let left_in = clean(slot.first().copied().unwrap_or(0.0));
         let right_in = clean(slot.get(1).copied().unwrap_or(left_in));
         let (mut left, mut right) = (f64::from(left_in), f64::from(right_in));
         for [band_left, band_right] in &mut self.bands {
            left = band_left.run(left);
            if channels == 2 {
               right = band_right.run(right);
            }
         }
         #[expect(clippy::cast_possible_truncation, reason = "back to the frame's floats")]
         let (mut left, mut right) = (left as f32, if channels == 2 { right as f32 } else { left as f32 });
         if let Some(room) = &mut self.room {
            (left, right) = room.run(left, right);
         }
         if channels == 2 {
            if let [l, r] = slot {
               (*l, *r) = (clean(left), clean(right));
            }
         } else if let Some(only) = slot.first_mut() {
            // A mono microphone hears both sides of the room.
            *only = clean(if self.room.is_some() { (left + right) / 2.0 } else { left });
         }
      }
   }
}

/// A left/right pan that changes nothing at the centre: the far side fades out and half of it
/// folds into the near side, so a hard pan is silent on the other side and keeps about its
/// loudness. As HaloAudio's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Balance {
   left_to_left:   f32,
   right_to_left:  f32,
   left_to_right:  f32,
   right_to_right: f32,
}

impl Balance {
   #[must_use]
   pub fn new(pan: f32) -> Self {
      let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
      if pan >= 0.0 {
         Self {
            left_to_left:   1.0 - pan,
            right_to_left:  0.0,
            left_to_right:  pan / 2.0,
            right_to_right: 1.0,
         }
      } else {
         Self {
            left_to_left:   1.0,
            right_to_left:  -pan / 2.0,
            left_to_right:  0.0,
            right_to_right: 1.0 + pan,
         }
      }
   }

   #[must_use]
   pub fn apply(&self, left: f32, right: f32) -> (f32, f32) {
      (
         left * self.left_to_left + right * self.right_to_left,
         left * self.left_to_right + right * self.right_to_right,
      )
   }
}

#[expect(clippy::cast_possible_truncation, reason = "clamped to i16's range first")]
fn to_i16(value: f32) -> i16 {
   if value.is_finite() { value.round().clamp(-32768.0, 32767.0) as i16 } else { 0 }
}

/// What a call voice's frame goes through after its decoder: a gain moving from `from` to `to`
/// over the frame (so a change never clicks), then, for a stereo frame, Force Mono and the pan.
/// Gains are clamped to 0..=1000%; samples saturate at 16 bits. With a gain of 1 throughout, no
/// mono and the pan centred, the frame is left exactly as it was.
pub fn voice_out(frame: &mut [i16], channels: usize, from: f32, to: f32, mono: bool, pan: f32) {
   let stereo = channels == 2;
   let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
   let shape = stereo && (mono || pan != 0.0);
   // A pan folds up to half of the far side into the near one, so the gain leaves room for it:
   // no channel ever comes out louder than 1000% of the louder one going in.
   let most = if stereo && pan != 0.0 { MOST_GAIN / (1.0 + pan.abs() / 2.0) } else { MOST_GAIN };
   let clamp = |gain: f32| if gain.is_finite() { gain.clamp(0.0, most) } else { 0.0 };
   let (from, to) = (clamp(from), clamp(to));
   if from == 1.0 && to == 1.0 && !shape {
      return;
   }
   let channels = channels.clamp(1, 2);
   let slots = frame.len() / channels;
   if slots == 0 {
      return;
   }
   let balance = Balance::new(pan);
   #[expect(clippy::cast_precision_loss, reason = "a frame is at most 5760 slots")]
   let step = (to - from) / slots as f32;
   for (index, slot) in frame.chunks_exact_mut(channels).enumerate() {
      // Each sample's own gain, clamped, so rounding never carries past the ceiling.
      #[expect(clippy::cast_precision_loss, reason = "a frame is at most 5760 slots")]
      let gain = (from + step * (index + 1) as f32).clamp(0.0, most);
      if stereo {
         if let [l, r] = slot {
            let (mut left, mut right) = (f32::from(*l) * gain, f32::from(*r) * gain);
            if mono {
               let mid = (left + right) / 2.0;
               (left, right) = (mid, mid);
            }
            if pan != 0.0 {
               (left, right) = balance.apply(left, right);
            }
            (*l, *r) = (to_i16(left), to_i16(right));
         }
      } else if let Some(only) = slot.first_mut() {
         *only = to_i16(f32::from(*only) * gain);
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn sine(frequency: f64, amplitude: f64, samples: usize) -> Vec<f32> {
      #[expect(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "test signal")]
      (0..samples)
         .map(|n| (amplitude * (std::f64::consts::TAU * frequency * n as f64 / RATE).sin()) as f32)
         .collect()
   }

   fn rms(samples: &[f32]) -> f64 {
      #[expect(clippy::cast_precision_loss, reason = "test")]
      let count = samples.len() as f64;
      (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / count).sqrt()
   }

   /// The chain's gain in dB at `frequency`, measured on a steady tone in 20 ms frames.
   fn response(fx: &MicFx, frequency: f64) -> f64 {
      let mut chain = MicChain::new(fx);
      // Long enough for the 25 Hz band to settle: two seconds.
      let came = sine(frequency, 0.25, 96_000);
      let mut out = came.clone();
      for frame in out.chunks_mut(960) {
         chain.run(frame, 1);
      }
      20.0 * (rms(&out[48_000..]) / rms(&came[48_000..])).log10()
   }

   #[test]
   fn neutral_settings_pass_every_bit_through() {
      // Halo's HaloAudio values: everything at its neutral setting, the equalizer on and flat too.
      for fx in [
         MicFx::default(),
         MicFx { eq: Some([0.0; 16]), ..MicFx::default() },
         MicFx { eq: Some(PRESETS[0]), q: 6.0, reverb_seconds: 6.0, reverb_tone: 1500.0, ..MicFx::default() },
      ] {
         let mut chain = MicChain::new(&fx);
         assert!(chain.is_neutral());
         // Speech-like noise with odd values, NaN-free, plus the edges of full scale.
         let mut came = sine(440.0, 0.7, 960);
         came[0] = 1.0;
         came[1] = -1.0;
         came[2] = f32::MIN_POSITIVE;
         came[3] = 1.5; // over full scale stays as Discord gave it
         let mut frame = came.clone();
         chain.run(&mut frame, 1);
         assert!(frame.iter().zip(&came).all(|(a, b)| a.to_bits() == b.to_bits()));
      }
      // The call voices at neutral: not a bit changes, mono or stereo.
      let came: Vec<i16> = (0..1920).map(|n| i16::try_from((n * 37) % 65_536 - 32_768).unwrap_or(0)).collect();
      for channels in [1, 2] {
         let mut frame = came.clone();
         voice_out(&mut frame, channels, 1.0, 1.0, false, 0.0);
         assert_eq!(frame, came);
      }
   }

   #[test]
   fn each_band_lifts_its_own_frequency_and_leaves_far_ones() {
      for (index, frequency) in EQ_FREQUENCIES.iter().enumerate() {
         let mut gains = [0.0; 16];
         gains[index] = 6.0;
         let fx = MicFx { eq: Some(gains), ..MicFx::default() };
         let at = response(&fx, *frequency);
         assert!((at - 6.0).abs() < 0.3, "band {frequency} Hz: {at:.2} dB at its centre");
         // Three octaves away nothing much moves.
         let far = if *frequency < 1000.0 { frequency * 8.0 } else { frequency / 8.0 };
         let off = response(&fx, far);
         assert!(off.abs() < 0.5, "band {frequency} Hz: {off:.2} dB at {far} Hz");
      }
      // A cut is as deep as asked, and the gain is clamped at 12 dB.
      let mut gains = [0.0; 16];
      gains[8] = -40.0;
      let cut = response(&MicFx { eq: Some(gains), ..MicFx::default() }, 1000.0);
      assert!((cut + 12.0).abs() < 0.3, "{cut:.2}");
   }

   #[test]
   fn the_telephone_preset_cuts_the_ends_and_lifts_the_middle() {
      let fx = MicFx { eq: Some(PRESETS[6]), ..MicFx::default() };
      assert!(response(&fx, 40.0) < -4.0);
      assert!(response(&fx, 630.0) > 2.0);
      assert!(response(&fx, 12_500.0) < -4.0);
   }

   #[test]
   fn reverb_leaves_a_tail_as_long_as_its_size_and_keeps_the_dry_voice() {
      let tail = |seconds: f32| {
         let mut chain = MicChain::new(&MicFx { reverb: 1.0, reverb_seconds: seconds, ..MicFx::default() });
         let mut click = vec![0.0_f32; 48_000 * 3];
         click[0] = 0.9;
         for frame in click.chunks_mut(960) {
            chain.run(frame, 1);
         }
         // How loud the tail still is a second after the click.
         rms(&click[48_000..52_800])
      };
      let (short, long) = (tail(0.3), tail(4.0));
      assert!(short < 1e-6, "a short room has died away: {short}");
      assert!(long > 1e-4, "a long room still rings: {long}");
      let mut chain = MicChain::new(&MicFx { reverb: 1.0, ..MicFx::default() });
      let mut click = vec![0.0_f32; 960];
      click[0] = 0.5;
      chain.run(&mut click, 1);
      assert_eq!(click[0], 0.5, "the dry click comes through as it was");
      assert!(click[1..576].iter().all(|s| *s == 0.0), "the room starts 12 ms later");
   }

   #[test]
   fn silence_switch_and_full_scale() {
      let mut chain = MicChain::new(&MicFx { off: true, ..MicFx::default() });
      let mut frame = sine(440.0, 0.9, 960);
      chain.run(&mut frame, 1);
      assert!(frame.iter().all(|s| s.to_bits() == 0));
      // A big boost on a loud voice stays within full scale, and NaN comes out as silence.
      let mut chain = MicChain::new(&MicFx { eq: Some([12.0; 16]), ..MicFx::default() });
      let mut frame = sine(1000.0, 0.99, 960);
      frame[5] = f32::NAN;
      chain.run(&mut frame, 1);
      assert!(frame.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
   }

   #[test]
   fn a_bad_sample_never_silences_what_follows() {
      let mut chain = MicChain::new(&MicFx { eq: Some(PRESETS[1]), reverb: 0.5, ..MicFx::default() });
      let mut frame = vec![0.3_f32; 960];
      frame[0] = f32::NAN;
      frame[1] = f32::INFINITY;
      chain.run(&mut frame, 1);
      let mut next = vec![0.3_f32; 960];
      chain.run(&mut next, 1);
      assert!(next.iter().all(|s| s.is_finite() && *s > 0.1), "{:?}", &next[..4]);
   }

   #[test]
   fn voice_gain_clamps_ramps_and_saturates() {
      // 1000% is the most: 20x asks for 10x.
      let mut frame = vec![100_i16; 960];
      voice_out(&mut frame, 1, 20.0, 20.0, false, 0.0);
      assert!(frame.iter().all(|s| *s == 1000));
      // Loud voices saturate instead of wrapping.
      let mut frame = vec![20_000_i16, -20_000];
      voice_out(&mut frame, 1, 10.0, 10.0, false, 0.0);
      assert_eq!(frame, [32_767, -32_768]);
      // Off is silence; a gain moving from 1 to 0 fades over the frame.
      let mut frame = vec![1000_i16; 960];
      voice_out(&mut frame, 1, 1.0, 0.0, false, 0.0);
      assert!(frame[0] > 990 && frame[959] == 0);
      assert!(frame.windows(2).all(|pair| pair[0] >= pair[1]));
      // Negative or NaN gains are silence, never inverted.
      let mut frame = vec![1000_i16; 4];
      voice_out(&mut frame, 1, f32::NAN, -3.0, false, 0.0);
      assert!(frame.iter().all(|s| *s == 0));
   }

   #[test]
   fn force_mono_and_pan_move_a_stereo_voice() {
      let mut frame = [1000_i16, -1000, 2000, 0];
      voice_out(&mut frame, 2, 1.0, 1.0, true, 0.0);
      assert_eq!(frame, [0, 0, 1000, 1000]);
      let mut frame = [1000_i16, 1000];
      voice_out(&mut frame, 2, 1.0, 1.0, false, 1.0);
      assert_eq!(frame, [0, 1500]);
      // At 1000% and hard right, no channel goes past 1000% of what came in.
      let mut frame = [1000_i16, 1000];
      voice_out(&mut frame, 2, 10.0, 10.0, false, 1.0);
      assert_eq!(frame, [0, 10_000]);
      let mut frame = [1000_i16, 1000];
      voice_out(&mut frame, 2, 10.0, 10.0, true, -0.5);
      assert!(frame.iter().all(|s| *s <= 10_000), "{frame:?}");
      // A long ramp to the ceiling at hard right ends on it, not past it.
      let mut frame = vec![3000_i16; 3840];
      voice_out(&mut frame, 2, 1.0, 10.0, false, 1.0);
      assert!(frame.iter().all(|s| *s <= 30_000), "{:?}", &frame[3836..]);
      // A mono voice has no pan to move.
      let mut frame = [1000_i16, 1000];
      voice_out(&mut frame, 1, 1.0, 1.0, false, 1.0);
      assert_eq!(frame, [1000, 1000]);
   }
}
