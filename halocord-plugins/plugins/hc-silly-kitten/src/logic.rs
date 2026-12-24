//! Kitten talk. Kept free of the SDK so it tests on the host.

/// Whole words swapped for kitten words, matched without caring about case.
pub const WORDS: [(&str, &str); 79] = [
   ("i", "nya"),
   ("you", "nyou"),
   ("he", "he 0-0"),
   ("she", "she -w-"),
   ("we", "we OwO"),
   ("they", "thwey :3"),
   ("me", "Mwee"),
   ("him", "Him"),
   ("us", "us OwO"),
   ("my", "Kittens"),
   ("your", "Nyours"),
   ("his", "his -w-"),
   ("our", "nyaour"),
   ("their", "thwey"),
   ("mine", "Kittens"),
   ("yours", "Masters"),
   ("that", "Nyat"),
   ("this", "dis"),
   ("these", "theze"),
   ("those", "thoze"),
   ("love", "luv~"),
   ("like", "lyk~"),
   ("play", "play~"),
   ("run", "run~"),
   ("walk", "walkies~"),
   ("eat", "nom~"),
   ("drink", "sip~"),
   ("man", "Daddy~"),
   ("part", "pwart"),
   ("eye", "eyenya"),
   ("government", "gov~"),
   ("company", "comp~"),
   ("home", "home~"),
   ("room", "room~"),
   ("mother", "mommy~"),
   ("father", "daddy~"),
   ("friend", "friend~"),
   ("family", "fam~"),
   ("story", "story~"),
   ("health", "health~"),
   ("president", "pres~"),
   ("money", "mwoney :3"),
   ("cat", "nyan~"),
   ("dog", "woof~"),
   ("food", "nom~"),
   ("own", "own~"),
   ("different", "diff~"),
   ("early", "early~"),
   ("public", "public~"),
   ("bad", "bad~"),
   ("major", "majr~"),
   ("clear", "clear~"),
   ("special", "spec~"),
   ("cute", "kawaii~"),
   ("happy", "happy~"),
   ("funny", "funny~"),
   ("once", "once~"),
   ("until", "until~"),
   ("when", "when~"),
   ("whenever", "whenever~"),
   ("nevertheless", "neverthless~"),
   ("nonetheless", "nonetheless~"),
   ("assuming", "assum~"),
   ("supposing", "suppose~"),
   ("yes", "yep~"),
   ("no", "nop~"),
   ("ok", "okie~"),
   ("okay", "okie~"),
   ("thanks", "thx~"),
   ("welcome", "welc~"),
   ("hey", "hewwo~"),
   ("hello", "hewwo~"),
   ("hi", "hewwo~"),
   ("bye", "bai~"),
   ("party", "party~"),
   ("lol", "lol~"),
   ("omg", "omg~"),
   ("wow", "wow~"),
   ("good", "gud~"),
];

/// The faces added after words.
pub const FACES: [&str; 10] = ["OwO", "UwU", "-w-", ":3", ";3c", ";3", "qwq", "0w0", "'w'", "-3-"];

/// A small seeded number maker, so the faces change from message to message.
pub struct Dice(u64);

impl Dice {
   pub const fn new(seed: u64) -> Self {
      Self(seed ^ 0x9E37_79B9_7F4A_7C15)
   }

   pub const fn next(&mut self) -> u64 {
      self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
      let mut z = self.0;
      z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
      z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
      z ^ (z >> 31)
   }

   /// True `percent` times in a hundred.
   pub const fn chance(&mut self, percent: u64) -> bool {
      self.next() % 100 < percent
   }

   pub fn face(&mut self, faces: &[String]) -> Option<String> {
      if faces.is_empty() {
         return None;
      }
      let at = usize::try_from(self.next() % faces.len() as u64).unwrap_or(0);
      faces.get(at).cloned()
   }
}

/// Faces from the setting, split by spaces, or the usual ones when it is empty.
pub fn faces(setting: &str) -> Vec<String> {
   let own: Vec<String> = setting.split_whitespace().map(str::to_owned).collect();
   if own.is_empty() { FACES.iter().map(|face| (*face).to_owned()).collect() } else { own }
}

/// Links, mentions, custom emoji and inline code are left alone.
fn kept(word: &str) -> bool {
   word.contains("://") || word.starts_with(['<', '@', '#', '`', ':'])
}

fn swap(word: &str) -> String {
   let end = word.trim_end_matches(|letter: char| !letter.is_alphanumeric());
   let tail = &word[end.len()..];
   let lower = end.to_lowercase();
   match WORDS.iter().find(|(from, _)| *from == lower) {
      Some((_, to)) => format!("{to}{tail}"),
      None => word.to_owned(),
   }
}

/// `text` in kitten talk, or as it was when it holds a code block or nothing.
pub fn kitten(text: &str, swap_words: bool, percent: u64, faces: &[String], dice: &mut Dice) -> String {
   if text.trim().is_empty() || text.contains("```") {
      return text.to_owned();
   }
   let mut out = String::new();
   let mut word = String::new();
   let mut added = false;
   let mut finish = |word: &mut String, out: &mut String, dice: &mut Dice| {
      if word.is_empty() {
         return;
      }
      if kept(word) {
         out.push_str(word);
      } else {
         out.push_str(&if swap_words { swap(word) } else { word.clone() });
         if dice.chance(percent)
            && let Some(face) = dice.face(faces)
         {
            out.push(' ');
            out.push_str(&face);
            added = true;
         }
      }
      word.clear();
   };
   for letter in text.chars() {
      if letter.is_whitespace() {
         finish(&mut word, &mut out, dice);
         out.push(letter);
      } else {
         word.push(letter);
      }
   }
   finish(&mut word, &mut out, dice);
   if !added && let Some(face) = dice.face(faces) {
      let trimmed = out.trim_end().len();
      out.insert_str(trimmed, &format!(" {face}"));
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn one(face: &str) -> Vec<String> {
      vec![face.to_owned()]
   }

   #[test]
   fn swaps_words() {
      let mut dice = Dice::new(1);
      assert_eq!(kitten("Hello, I love you!", true, 0, &one(":3"), &mut dice), "hewwo~, nya luv~ nyou! :3");
      assert_eq!(kitten("Hello you", false, 0, &one(":3"), &mut dice), "Hello you :3");
   }

   #[test]
   fn leaves_links_and_code() {
      let mut dice = Dice::new(2);
      assert_eq!(
         kitten("hi <@123> https://x.test/you :wave:", true, 0, &one("OwO"), &mut dice),
         "hewwo~ <@123> https://x.test/you :wave: OwO"
      );
      assert_eq!(kitten("```you```", true, 100, &one("OwO"), &mut dice), "```you```");
      assert_eq!(kitten("  ", true, 100, &one("OwO"), &mut dice), "  ");
   }

   #[test]
   fn adds_faces_by_chance() {
      let mut dice = Dice::new(3);
      assert_eq!(kitten("a b", false, 100, &one("UwU"), &mut dice), "a UwU b UwU");
      assert_eq!(faces("  "), FACES.map(str::to_owned).to_vec());
      assert_eq!(faces(":3 x3"), vec![":3".to_owned(), "x3".to_owned()]);
      let mut dice = Dice::new(4);
      let hits = (0..1000).filter(|_| dice.chance(30)).count();
      assert!((200..400).contains(&hits));
   }
}
