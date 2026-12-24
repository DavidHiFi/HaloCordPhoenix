//! Grammar's two passes, as in TestCord's plugin: a capital at the start of each sentence,
//! then apostrophes put back into common contractions.

const CONTRACTIONS: &[&str] = &[
   "wasn't", "can't", "don't", "won't", "isn't", "aren't", "haven't", "hasn't", "hadn't", "doesn't",
   "didn't", "shouldn't", "wouldn't", "couldn't", "i'm", "you're", "he's", "she's", "it's", "they're",
   "that's", "who's", "what's", "there's", "here's", "how's", "where's", "when's", "why's", "let's",
   "you'll", "i'll", "they'll", "it'll", "i've", "you've", "we've", "they've", "you'd", "he'd",
   "she'd", "it'd", "we'd", "they'd", "y'all",
];

/// Splits a comma list into trimmed, lower-case words, dropping blanks.
#[must_use]
pub fn word_list(list: &str) -> Vec<String> {
   list
      .split(',')
      .map(|word| word.trim().to_lowercase())
      .filter(|word| !word.is_empty())
      .collect()
}

/// Upper-cases the first letter of each sentence. A sentence ends at a letter or digit
/// followed by a full stop and a space. Sentences starting with a blocked word are left.
#[must_use]
pub fn capitalise(text: &str, blocked: &[String]) -> String {
   let mut out = String::with_capacity(text.len());
   let mut start = true;
   let mut previous: [Option<char>; 2] = [None, None];
   let mut rest = text;
   while let Some(letter) = rest.chars().next() {
      if start {
         let lower = rest.to_lowercase();
         let skip = blocked.iter().any(|word| lower.starts_with(word.as_str()));
         if !skip {
            out.extend(letter.to_uppercase());
         } else {
            out.push(letter);
         }
         start = false;
      } else {
         if letter.is_whitespace()
            && previous[1] == Some('.')
            && previous[0].is_some_and(|before| before.is_alphanumeric() || before == '_')
         {
            out.push(letter);
            start = true;
            previous = [Some('.'), Some(letter)];
            rest = &rest[letter.len_utf8()..];
            continue;
         }
         out.push(letter);
      }
      previous = [previous[1], Some(letter)];
      rest = &rest[letter.len_utf8()..];
   }
   out
}

/// Gives `word` the upper and lower case of `like`, letter by letter, skipping apostrophes.
fn same_case(word: &str, like: &str) -> String {
   let mut cases = like.chars().map(char::is_uppercase);
   word
      .chars()
      .map(|letter| {
         if !letter.is_ascii_alphabetic() {
            return letter;
         }
         if cases.next().unwrap_or(false) {
            letter.to_ascii_uppercase()
         } else {
            letter
         }
      })
      .collect()
}

/// Puts the apostrophe back into each whole word, split on spaces, that is a known
/// contraction without one. Words in `skip` are left as typed.
#[must_use]
pub fn contractions(text: &str, skip: &[String]) -> String {
   text
      .split(' ')
      .map(|word| {
         let lower = word.to_lowercase();
         if skip.contains(&lower) {
            return word.to_owned();
         }
         CONTRACTIONS
            .iter()
            .find(|full| full.replace('\'', "") == lower)
            .map_or_else(|| word.to_owned(), |full| same_case(full, word))
      })
      .collect::<Vec<_>>()
      .join(" ")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn capitals() {
      assert_eq!(capitalise("hi there. how are you", &[]), "Hi there. How are you");
      assert_eq!(capitalise("e.g. stuff", &[]), "E.g. Stuff");
      assert_eq!(capitalise("ok... sure", &[]), "Ok... sure");
      assert_eq!(capitalise("", &[]), "");
   }

   #[test]
   fn blocked_words() {
      let blocked = word_list("lol, brb");
      assert_eq!(capitalise("lol yes. brb now. ok", &blocked), "lol yes. brb now. Ok");
      assert!(word_list("").is_empty());
   }

   #[test]
   fn apostrophes() {
      assert_eq!(contractions("i dont know, IM sure", &[]), "i don't know, I'M sure");
      assert_eq!(contractions("Youre right", &[]), "You're right");
      assert_eq!(contractions("its fine", &word_list("its")), "its fine");
      assert_eq!(contractions("dont.", &[]), "dont.");
   }
}
