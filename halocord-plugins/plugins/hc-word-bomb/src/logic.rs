//! Word picking for Word Bomb, kept apart so it can be tested without the host.

pub const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz";
const RARE: &str = "zyxwvkq";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
   Normal,
   /// Long words, 13 letters or more.
   Pro,
   /// Short words, 7 letters or fewer.
   Noob,
}

pub struct Rules<'a> {
   pub mode:     Mode,
   pub no_space: bool,
   pub bad:      &'a [String],
   pub missing:  &'a str,
}

fn allowed(word: &str, syllable: &str, rules: &Rules) -> bool {
   word.contains(syllable)
      && !rules.bad.iter().any(|bad| bad == word)
      && !(rules.no_space && (word.contains(' ') || word.contains('-')))
      && match rules.mode {
         Mode::Pro => word.chars().count() >= 13,
         Mode::Noob => word.chars().count() <= 7,
         Mode::Normal => true,
      }
}

/// Higher is better: each missing letter counts most, rare ones a little more, then how common
/// the word is (its place in the list), then the length the mode likes.
fn score(word: &str, index: usize, rules: &Rules) -> i64 {
   let mut seen = String::new();
   let mut score = 0_i64;
   for letter in word.chars() {
      if rules.missing.contains(letter) && !seen.contains(letter) {
         seen.push(letter);
         score += if RARE.contains(letter) { 120 } else { 100 };
      }
   }
   score += 100_i64.saturating_sub(i64::try_from(index / 1000).unwrap_or(i64::MAX)).max(0);
   let length = i64::try_from(word.chars().count()).unwrap_or(0);
   match rules.mode {
      Mode::Pro => score += length * 5,
      Mode::Noob => score -= length * 10,
      Mode::Normal => {},
   }
   score
}

/// The best `count` words holding `syllable`, best first. `words` is ordered most common first.
pub fn pick(words: &[String], syllable: &str, rules: &Rules, count: usize) -> Vec<String> {
   let syllable = syllable.trim().to_lowercase();
   if syllable.is_empty() {
      return Vec::new();
   }
   let mut found: Vec<(i64, usize, &String)> = words
      .iter()
      .enumerate()
      .filter(|(_, word)| allowed(word, &syllable, rules))
      .map(|(index, word)| (score(word, index, rules), index, word))
      .collect();
   found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
   found.into_iter().take(count).map(|(_, _, word)| word.clone()).collect()
}

/// The letters still missing after `word` is played, starting over once all are used.
pub fn after(missing: &str, word: &str) -> String {
   let left: String = missing.chars().filter(|letter| !word.contains(*letter)).collect();
   if left.is_empty() { ALPHABET.to_owned() } else { left }
}

/// One word per line or a JSON list, cleaned: lower case, 3 to 15 letters, no names.
pub fn clean(words: impl Iterator<Item = String>, into: &mut Vec<String>) {
   for word in words {
      let word = word.split_whitespace().next().unwrap_or("").trim_matches('"').to_owned();
      let length = word.chars().count();
      let named = word.chars().next().is_some_and(char::is_uppercase);
      if (3..=15).contains(&length) && !named && !into.contains(&word) {
         into.push(word);
      }
   }
}

pub fn datamuse_url(syllable: &str) -> String {
   let syllable: String = syllable
      .trim()
      .to_lowercase()
      .chars()
      .filter(|c| c.is_alphabetic())
      .collect();
   format!("https://api.datamuse.com/words?sp=*{syllable}*&max=1000")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn list(words: &[&str]) -> Vec<String> {
      words.iter().map(|word| (*word).to_owned()).collect()
   }

   #[test]
   fn picks_missing_letters_first() {
      let words = list(&["cat", "catalog", "quizcat", "scatter"]);
      let rules = Rules { mode: Mode::Normal, no_space: true, bad: &[], missing: "qzu" };
      assert_eq!(pick(&words, "CAT", &rules, 1), vec!["quizcat".to_owned()]);
      let bad = list(&["quizcat"]);
      let rules = Rules { bad: &bad, ..rules };
      assert!(!pick(&words, "cat", &rules, 5).contains(&"quizcat".to_owned()));
      let rules = Rules { mode: Mode::Noob, ..rules };
      assert_eq!(pick(&words, "cat", &rules, 1), vec!["cat".to_owned()]);
   }

   #[test]
   fn tracks_alphabet_and_cleans() {
      assert_eq!(after("abc", "cab"), ALPHABET);
      assert_eq!(after("abcz", "cab"), "z");
      let mut into = Vec::new();
      clean(list(&["Paris", "chat 120", "\"maison\"", "ab", "chat"]).into_iter(), &mut into);
      assert_eq!(into, list(&["chat", "maison"]));
      assert_eq!(datamuse_url(" Ti*& "), "https://api.datamuse.com/words?sp=*ti*&max=1000");
   }
}
