//! Finds blocked words outside code and swaps each for a harmless one.

pub const SLURS: &[&str] = &[
   "retard", "retarded", "faggot", "fag", "tranny", "spic", "wetback", "chink", "kike", "coon", "gook", "paki",
];
pub const SEXUAL_NOUNS: &[&str] =
   &["cum", "cunt", "dick", "pussy", "slut", "whore", "boobs", "boobies", "tits", "blowjob", "porn", "boner"];
pub const SEXUAL_VERBS: &[&str] = &["fuck", "fucks", "fucking", "cumming"];
pub const INSULT_NOUNS: &[&str] =
   &["idiot", "moron", "imbecile", "dumbass", "loser", "pathetic", "worthless", "garbage", "trash"];
pub const INSULT_VERBS: &[&str] = &["kill", "murder", "destroy", "ruin", "obliterate"];
pub const BRAINROT: &[&str] =
   &["skibidi", "gyatt", "rizzler", "rizz", "mewing", "mew", "ohio", "boykisser", "nettspend", "hawk tuah"];
pub const OTHERS: &[&str] = &["kotlin", "avast", "iphone", "apple music"];

pub const NOUNS: &str = "pasta, kebab, cake, potato, waffle, computer, keyboard, woman, monster truck, umbrella, mosque, queen, storm, physics, bathroom, airport, owner, mom, good, java, hamburger, plant, dragon, wizard, noodle, penguin, robot";
pub const VERBS: &str = "love, hug, teach, marry, dance, explode, melt, brush, date, freeze, tickle, free, feed, water, high five, respect, admire, thank, comfort, welcome";

/// Which pool a match draws its replacement from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pool {
   Noun,
   Verb,
}

/// The words to block, with the pool each one draws from, plus whether the slur pattern is on.
#[derive(Default)]
pub struct Rules {
   words:   Vec<(Vec<char>, Pool)>,
   pattern: bool,
}

impl Rules {
   pub fn add(&mut self, words: &[&str], pool: Pool) {
      for word in words {
         let word: Vec<char> = word.trim().to_lowercase().chars().collect();
         if !word.is_empty() && !self.words.iter().any(|(known, _)| *known == word) {
            self.words.push((word, pool));
         }
      }
      // Longest first, so "fucking" wins over "fuck" and leaves no "ing" behind.
      self.words.sort_by_key(|word| std::cmp::Reverse(word.0.len()));
   }

   pub const fn slur_pattern(&mut self) {
      self.pattern = true;
   }

   #[must_use]
   pub const fn is_empty(&self) -> bool {
      self.words.is_empty() && !self.pattern
   }
}

/// A comma or line separated list, trimmed, empties dropped.
#[must_use]
pub fn list(text: &str) -> Vec<String> {
   text.split([',', '\n']).map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn word_char(c: char) -> bool {
   c.is_alphanumeric() || c == '_'
}

fn boundary(chars: &[char], at: usize) -> bool {
   let before = at.checked_sub(1).and_then(|i| chars.get(i)).is_some_and(|c| word_char(*c));
   let after = chars.get(at).is_some_and(|c| word_char(*c));
   before != after
}

fn same(a: char, b: char) -> bool {
   a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Length of `\bn[i1!]{1,2}(gg[a@3e]+|g[a@3e]{2,})\w*` at `at`, if it matches there. TestCord's
/// pattern had only the single-g half, which missed the spellings it was written for.
fn pattern_at(chars: &[char], at: usize) -> Option<usize> {
   if !boundary(chars, at) || !chars.get(at).is_some_and(|c| same(*c, 'n')) {
      return None;
   }
   let mut i = at + 1;
   let run = |i: &mut usize, set: &[char], most: usize| {
      let start = *i;
      while *i - start < most && chars.get(*i).is_some_and(|c| set.iter().any(|s| same(*c, *s))) {
         *i += 1;
      }
      *i - start
   };
   if run(&mut i, &['i', '1', '!'], 2) == 0 {
      return None;
   }
   let gees = run(&mut i, &['g'], 2);
   let vowels = run(&mut i, &['a', '@', '3', 'e'], usize::MAX);
   if gees == 0 || vowels == 0 || (gees == 1 && vowels < 2) {
      return None;
   }
   while chars.get(i).is_some_and(|c| word_char(*c)) {
      i += 1;
   }
   Some(i - at)
}

fn word_at(rules: &Rules, chars: &[char], at: usize) -> Option<(usize, Pool)> {
   if !boundary(chars, at) {
      return None;
   }
   rules.words.iter().find_map(|(word, pool)| {
      let end = at + word.len();
      let hit = chars.get(at..end).is_some_and(|run| run.iter().zip(word).all(|(a, b)| same(*a, *b)));
      (hit && boundary(chars, end)).then_some((word.len(), *pool))
   })
}

fn clean_text(rules: &Rules, text: &str, pick: &mut impl FnMut(Pool) -> String) -> String {
   let chars: Vec<char> = text.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut at = 0;
   while at < chars.len() {
      let hit = word_at(rules, &chars, at).or_else(|| rules.pattern.then(|| pattern_at(&chars, at)).flatten().map(|len| (len, Pool::Noun)));
      if let Some((len, pool)) = hit {
         out.push_str(&pick(pool));
         at += len;
      } else {
         out.push(chars[at]);
         at += 1;
      }
   }
   out
}

/// Splits off fenced blocks and inline code, which are left alone.
fn parts(text: &str) -> Vec<(bool, &str)> {
   let mut parts = Vec::new();
   let mut rest = text;
   let mut plain = 0;
   let mut cursor = 0;
   while let Some(found) = rest[cursor..].find('`') {
      let start = cursor + found;
      let end = if rest[start..].starts_with("```") {
         rest[start + 3..].find("```").map(|close| start + 3 + close + 3)
      } else {
         rest[start + 1..].find(['`', '\n']).filter(|close| rest[start + 1 + close..].starts_with('`')).map(|close| start + 1 + close + 1)
      };
      match end {
         Some(end) => {
            if start > plain {
               parts.push((false, &rest[plain..start]));
            }
            parts.push((true, &rest[start..end]));
            rest = &rest[end..];
            plain = 0;
            cursor = 0;
         }
         None => cursor = start + 1,
      }
   }
   if !rest.is_empty() {
      parts.push((false, rest));
   }
   parts
}

/// `text` with every blocked word outside code swapped by `pick`.
pub fn clean(rules: &Rules, text: &str, mut pick: impl FnMut(Pool) -> String) -> String {
   if rules.is_empty() {
      return text.to_owned();
   }
   parts(text).into_iter().map(|(code, part)| if code { part.to_owned() } else { clean_text(rules, part, &mut pick) }).collect()
}

/// A small xorshift, enough to vary the replacements.
pub struct Dice(u64);

impl Dice {
   #[must_use]
   pub const fn new(seed: u64) -> Self {
      Self(seed | 1)
   }

   pub fn roll(&mut self, sides: usize) -> usize {
      self.0 ^= self.0 << 13;
      self.0 ^= self.0 >> 7;
      self.0 ^= self.0 << 17;
      #[expect(clippy::cast_possible_truncation, reason = "the result is below sides, a usize")]
      let roll = (self.0 % sides.max(1) as u64) as usize;
      roll
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn rules() -> Rules {
      let mut rules = Rules::default();
      rules.add(SEXUAL_VERBS, Pool::Verb);
      rules.add(INSULT_NOUNS, Pool::Noun);
      rules.add(OTHERS, Pool::Noun);
      rules.slur_pattern();
      rules
   }

   fn fixed(pool: Pool) -> String {
      match pool {
         Pool::Noun => "cake".to_owned(),
         Pool::Verb => "hug".to_owned(),
      }
   }

   #[test]
   fn swaps_whole_words_longest_first() {
      let rules = rules();
      assert_eq!(clean(&rules, "you IDIOT, fucking hell", fixed), "you cake, hug hell");
      assert_eq!(clean(&rules, "idiotic trashcan", fixed), "idiotic trashcan");
      assert_eq!(clean(&rules, "I use Apple Music daily", fixed), "I use cake daily");
      assert_eq!(clean(&rules, "n1gg@ and n!ggers", fixed), "cake and cake");
      assert_eq!(clean(&rules, "nigh, ninja, Nigeria and Niger", fixed), "nigh, ninja, Nigeria and Niger");
   }

   #[test]
   fn leaves_code_alone() {
      let rules = rules();
      assert_eq!(clean(&rules, "idiot `idiot` idiot", fixed), "cake `idiot` cake");
      assert_eq!(clean(&rules, "```\nkill idiot\n``` idiot", fixed), "```\nkill idiot\n``` cake");
      assert_eq!(clean(&rules, "a ` idiot", fixed), "a ` cake");
      assert_eq!(clean(&Rules::default(), "idiot", fixed), "idiot");
   }

   #[test]
   fn reads_lists_and_rolls() {
      assert_eq!(list(" a, b c ,\n,d "), ["a", "b c", "d"]);
      let mut dice = Dice::new(7);
      assert!((0..100).all(|_| dice.roll(5) < 5));
      assert_eq!(Dice::new(0).roll(0), 0);
   }
}
