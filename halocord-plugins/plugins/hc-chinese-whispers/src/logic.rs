//! Picks the languages a message passes through and builds the translate links, with no Sunbird
//! calls, so it tests on the host.

/// Languages Google's free translate page knows, picked for how far they drift.
pub const LANGUAGES: &[&str] = &[
   "zh-CN", "ja", "ko", "ru", "ar", "hi", "fi", "hu", "tr", "el", "th", "vi", "pl", "sw", "is", "eu", "ga",
   "cy", "mt", "yo", "zu", "mn", "ka", "hy", "km", "lo", "my", "ne", "si", "ta", "te",
];

/// A small repeatable random source, seeded from the clock.
pub struct Dice(u64);

impl Dice {
   #[must_use]
   pub fn new(seed: u64) -> Self {
      Self(seed | 1)
   }

   pub fn roll(&mut self, below: usize) -> usize {
      // xorshift64
      self.0 ^= self.0 << 13;
      self.0 ^= self.0 >> 7;
      self.0 ^= self.0 << 17;
      usize::try_from(self.0 % below.max(1) as u64).unwrap_or(0)
   }
}

/// The hops a message takes: `count` languages, in `LANGUAGES` order unless `shuffle`, never the
/// same one twice in a row, ending back in `home`.
#[must_use]
pub fn route(count: usize, shuffle: bool, home: &str, dice: &mut Dice) -> Vec<String> {
   let mut hops: Vec<String> = Vec::new();
   let start = dice.roll(LANGUAGES.len());
   for at in 0..count.clamp(1, 20) {
      let pick = if shuffle { dice.roll(LANGUAGES.len()) } else { (start + at) % LANGUAGES.len() };
      let mut language = LANGUAGES[pick];
      if hops.last().is_some_and(|last| last == language) {
         language = LANGUAGES[(pick + 1) % LANGUAGES.len()];
      }
      hops.push(language.to_owned());
   }
   hops.push(home.to_owned());
   hops
}

/// `text` made safe for a link.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::new();
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The free translate link for one hop.
#[must_use]
pub fn link(text: &str, to: &str) -> String {
   format!(
      "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
      encode(to),
      encode(text)
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn routes_end_at_home() {
      let mut dice = Dice::new(42);
      let hops = route(5, true, "en", &mut dice);
      assert_eq!(hops.len(), 6);
      assert_eq!(hops.last().map(String::as_str), Some("en"));
      assert!(hops.windows(2).all(|pair| pair[0] != pair[1]));
      assert_eq!(route(0, false, "en", &mut dice).len(), 2);
      assert_eq!(route(99, false, "en", &mut dice).len(), 21);
   }

   #[test]
   fn ordered_routes_walk_the_list() {
      let mut dice = Dice::new(7);
      let hops = route(3, false, "en", &mut dice);
      let first = LANGUAGES.iter().position(|language| *language == hops[0]).unwrap_or(0);
      assert_eq!(hops[1], LANGUAGES[(first + 1) % LANGUAGES.len()]);
   }

   #[test]
   fn links_are_encoded() {
      assert_eq!(encode("a b&é"), "a%20b%26%C3%A9");
      assert!(link("hi there", "ja").ends_with("tl=ja&dt=t&q=hi%20there"));
   }
}
