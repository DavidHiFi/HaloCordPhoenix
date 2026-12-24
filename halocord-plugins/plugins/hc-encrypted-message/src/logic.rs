//! TestCord's EncryptedMessage scrambler, byte for byte, so messages read both ways.

/// Zero-width marks every scrambled message starts with.
pub const MARKER: &str = "\u{200B}\u{200C}\u{200D}";
/// How many techniques a message can use, as TestCord numbers them.
pub const TECHNIQUES: u32 = 400;
/// Discord's message limit, counted the way Discord counts it.
pub const MOST_LENGTH: usize = 2000;

const PREFIX: &str = "NC:";

const NOISE: [&str; 21] = [
   "§¤¦¶†‡•‰™©®",
   "αβγδεζηθικλμ",
   "╔╗╚╝║═╬╠╣╦╩┼",
   "░▒▓█▄▀▐▌◆◇○●",
   "∀∂∃∅∆∇∈∏∑∞∝√",
   "①②③④⑤⑥⑦⑧⑨⑩⑪",
   "ⒶⒷⒸⒹⒺⒻⒼⒽⒾⒿⓀ",
   "♠♣♦♥♤♧♢♡★☆✦",
   "♈♉♊♋♌♍♎♏♐♑♒♓",
   "☀☁☂☃❿❀❁❂❃❄❅",
   "⚀⚁⚂⚃⚄⚅◐◑◒◓◔",
   "▲△▴▵▶▷▸▹►▻▼▽",
   "⊕⊖⊗⊘⊙⊚⊛⊜⊝⊞⊟",
   "←→↑↓↔↕↖↗↘↙↚↛",
   "⌐¬√∛∜∝∞∟∠∡∢∣",
   "₠₡₢₣₤₥₦₧₨₩₪₫",
   "♩♪♫♬♭♮♯◊♦◈◇",
   "≈≉≊≋≌≍≎≏≐≑≒≓",
   "⊛⊕⊗⊘⊙⊚⊜⊝⊞⊟⟐",
   "✕✖✗✘✙✚✛✜✝✞✟",
   "☰☱☲☳☴☵☶☷⚊⚋⚌",
];

/// mulberry32, as TestCord seeds it.
struct Rng(u32);

impl Rng {
   fn next(&mut self) -> u32 {
      self.0 = self.0.wrapping_add(0x6D2B_79F5);
      let seed = self.0;
      let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
      t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
      t ^ (t >> 14)
   }

   /// `Math.floor(rng() * n)`, exactly.
   fn below(&mut self, n: u32) -> u32 {
      ((u64::from(self.next()) * u64::from(n)) >> 32) as u32
   }

   /// `rng() < 0.35`, exactly.
   fn chance(&mut self) -> bool {
      f64::from(self.next()) / 4_294_967_296.0 < 0.35
   }
}

fn base(technique: u32) -> u32 {
   (technique + 1).wrapping_mul(7919).wrapping_add(31337)
}

fn sbox(seed: u32) -> [u8; 256] {
   let mut rng = Rng(seed);
   let mut table = [0_u8; 256];
   for (slot, value) in table.iter_mut().zip(0_u8..=255) {
      *slot = value;
   }
   for i in (1..256_u32).rev() {
      let j = rng.below(i + 1);
      table.swap(i as usize, j as usize);
   }
   table
}

/// Whether `text` looks scrambled.
pub fn scrambled(text: &str) -> bool {
   text.starts_with(MARKER)
}

/// Discord's length for `text`, in UTF-16 units.
pub fn length(text: &str) -> usize {
   text.encode_utf16().count()
}

/// Scrambles `plain` with `technique` (0 to 399).
pub fn encrypt(plain: &str, technique: u32) -> String {
   let start = base(technique);
   let mut xor = Rng(start);
   let table = sbox(start.wrapping_add(65537));
   let mut noise = Rng(start.wrapping_add(99991));
   let charset: Vec<char> = NOISE[technique as usize % NOISE.len()].chars().collect();
   let mut out = String::from(MARKER);
   for byte in PREFIX.bytes().chain(plain.bytes()) {
      let mixed = byte ^ (xor.below(256) as u8);
      out.push_str(&format!("{:02x}", table[usize::from(mixed)]));
      if noise.chance() {
         out.push(charset[noise.below(charset.len() as u32) as usize]);
      }
   }
   out
}

/// Unscrambles `text` with `technique`, or `None` when it does not fit.
pub fn decrypt(text: &str, technique: u32) -> Option<String> {
   let body = text.strip_prefix(MARKER)?;
   let hex: Vec<u8> = body.bytes().filter(u8::is_ascii_hexdigit).collect();
   if hex.len() < 2 || hex.len() % 2 != 0 {
      return None;
   }
   let start = base(technique);
   let mut xor = Rng(start);
   let table = sbox(start.wrapping_add(65537));
   let mut inverse = [0_u8; 256];
   for (index, value) in (0_u8..=255).zip(table) {
      inverse[usize::from(value)] = index;
   }
   let mut plain = Vec::with_capacity(hex.len() / 2);
   for pair in hex.chunks(2) {
      let byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
      plain.push(inverse[usize::from(byte)] ^ (xor.below(256) as u8));
   }
   String::from_utf8(plain).ok()?.strip_prefix(PREFIX).map(str::to_owned)
}

/// Tries every technique, returning the text and the technique that fit.
pub fn auto_decrypt(text: &str) -> Option<(String, u32)> {
   if !scrambled(text) {
      return None;
   }
   (0..TECHNIQUES).find_map(|technique| decrypt(text, technique).map(|plain| (plain, technique)))
}

/// A technique from a changing seed, like the time.
pub fn pick(seed: u64) -> u32 {
   let mut rng = Rng((seed ^ (seed >> 32)) as u32);
   rng.below(TECHNIQUES)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn round_trips_every_technique() {
      for technique in 0..TECHNIQUES {
         let text = format!("hello {technique} wörld ✓");
         assert_eq!(decrypt(&encrypt(&text, technique), technique).as_deref(), Some(text.as_str()));
      }
   }

   #[test]
   fn finds_the_technique() {
      let scrambled = encrypt("meet at 8", 217);
      let (plain, technique) = auto_decrypt(&scrambled).unwrap();
      assert_eq!(plain, "meet at 8");
      assert_eq!(decrypt(&scrambled, technique).as_deref(), Some("meet at 8"));
   }

   #[test]
   fn matches_testcord_output() {
      // Made by running TestCord's own JavaScript.
      assert_eq!(encrypt("hi", 0), format!("{MARKER}62¦f1014a76"));
      assert_eq!(encrypt("meet at 8", 217), format!("{MARKER}bd♡977fc829♢de8b♢ae6e7d81d7"));
      assert_eq!(encrypt("wörld ✓", 399), format!("{MARKER}59a4a83ace‡a447ed36bf65eb•8a®"));
   }

   #[test]
   fn sbox_is_a_permutation() {
      let mut seen = [false; 256];
      for value in sbox(12345) {
         seen[usize::from(value)] = true;
      }
      assert!(seen.iter().all(|&hit| hit));
   }

   #[test]
   fn noise_is_ignored() {
      let out = encrypt("noise test", 5);
      assert_eq!(decrypt(&out, 5).as_deref(), Some("noise test"));
      assert!(decrypt(&out, 6).is_none());
   }

   #[test]
   fn rejects_plain_text() {
      assert!(auto_decrypt("just a message").is_none());
      assert!(decrypt(&format!("{MARKER}zz"), 0).is_none());
   }

   #[test]
   fn picks_in_range() {
      for seed in [0, 1, 1_700_000_000_000, u64::MAX] {
         assert!(pick(seed) < TECHNIQUES);
      }
   }

   #[test]
   fn counts_like_discord() {
      assert_eq!(length("ab"), 2);
      assert_eq!(length("😀"), 2);
   }
}
