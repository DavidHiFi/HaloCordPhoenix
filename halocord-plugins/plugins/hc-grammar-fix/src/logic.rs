//! GrammarFix's three passes, as in TestCord's plugin: word swaps from a list, a full
//! stop at the end, and capitals after each full stop, question or exclamation mark.

/// Word swaps, kept lower-case and longest first so the longest match wins.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Swaps(Vec<(String, String)>);

impl Swaps {
   /// Builds the list from `(wrong, right)` pairs. Blank or repeated keys are dropped.
   #[must_use]
   pub fn new<I: IntoIterator<Item = (String, String)>>(pairs: I) -> Self {
      let mut list: Vec<(String, String)> = Vec::new();
      for (wrong, right) in pairs {
         let wrong = wrong.trim().to_lowercase();
         if wrong.is_empty() || list.iter().any(|(seen, _)| *seen == wrong) {
            continue;
         }
         list.push((wrong, right.trim().to_owned()));
      }
      list.sort_by_key(|(wrong, _)| std::cmp::Reverse(wrong.len()));
      Self(list)
   }

   /// Reads `wrong=right` pairs split by commas or new lines.
   #[must_use]
   pub fn parse(list: &str) -> Vec<(String, String)> {
      list
         .split([',', '\n'])
         .filter_map(|pair| pair.split_once('='))
         .map(|(wrong, right)| (wrong.to_owned(), right.to_owned()))
         .collect()
   }

   #[cfg(test)]
   #[must_use]
   pub fn len(&self) -> usize {
      self.0.len()
   }

   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.0.is_empty()
   }
}

fn word_char(letter: char) -> bool {
   letter.is_ascii_alphanumeric()
}

/// Swaps every whole-word match, upper or lower case. A word ends where a character
/// that is not an ASCII letter or digit starts.
#[must_use]
pub fn swap_words(text: &str, swaps: &Swaps) -> String {
   if swaps.is_empty() {
      return text.to_owned();
   }
   let lower = text.to_lowercase();
   if lower.len() != text.len() {
      return swap_slow(text, swaps);
   }
   let mut out = String::with_capacity(text.len());
   let mut at = 0;
   let mut before: Option<char> = None;
   while at < text.len() {
      let boundary = before.is_none_or(|letter| !word_char(letter));
      if boundary {
         let hit = swaps.0.iter().find(|(wrong, _)| {
            lower[at..].starts_with(wrong.as_str())
               && lower[at + wrong.len()..].chars().next().is_none_or(|next| !word_char(next))
         });
         if let Some((wrong, right)) = hit {
            out.push_str(right);
            at += wrong.len();
            before = wrong.chars().last();
            continue;
         }
      }
      let letter = text[at..].chars().next().unwrap_or(' ');
      out.push(letter);
      before = Some(letter);
      at += letter.len_utf8();
   }
   out
}

/// The same as `swap_words` for text whose lower case changes its length.
fn swap_slow(text: &str, swaps: &Swaps) -> String {
   let letters: Vec<char> = text.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut at = 0;
   while at < letters.len() {
      let boundary = at == 0 || !word_char(letters[at - 1]);
      let hit = boundary.then(|| {
         swaps.0.iter().find(|(wrong, _)| {
            let size = wrong.chars().count();
            at + size <= letters.len()
               && letters[at..at + size].iter().collect::<String>().to_lowercase() == *wrong
               && letters.get(at + size).is_none_or(|next| !word_char(*next))
         })
      });
      if let Some(Some((wrong, right))) = hit {
         out.push_str(right);
         at += wrong.chars().count();
      } else {
         out.push(letters[at]);
         at += 1;
      }
   }
   out
}

/// Adds a full stop when the message ends in a letter or digit and its last word is not a link.
#[must_use]
pub fn punctuate(text: &str) -> String {
   let ends_in_word = text.chars().last().is_some_and(|letter| letter.is_ascii_alphanumeric());
   let last_word = text.rsplit(' ').next().unwrap_or("");
   if ends_in_word && !last_word.starts_with("http") {
      format!("{text}.")
   } else {
      text.to_owned()
   }
}

/// Capitals after `.`, `!` or `?` and any spaces, then the first letter unless the
/// message starts with a link.
#[must_use]
pub fn capitalise(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut after_mark = false;
   for word in text.split_inclusive(char::is_whitespace) {
      if word.starts_with("http") {
         // A link keeps its case; TestCord's version capitalised after its dots.
         out.push_str(word);
         after_mark = word.trim_end().ends_with(['.', '!', '?']);
         continue;
      }
      capitalise_word(word, &mut after_mark, &mut out);
   }
   if out.starts_with("http") {
      return out;
   }
   let mut letters = out.chars();
   letters
      .next()
      .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn capitalise_word(word: &str, after_mark: &mut bool, out: &mut String) {
   for letter in word.chars() {
      if *after_mark && (letter.is_ascii_alphanumeric() || letter == '_') {
         out.push(letter.to_ascii_uppercase());
         *after_mark = false;
         continue;
      }
      if matches!(letter, '.' | '!' | '?') {
         *after_mark = true;
      } else if !letter.is_whitespace() {
         *after_mark = false;
      }
      out.push(letter);
   }
}

/// What the plugin does to one message.
pub struct Passes<'a> {
   pub swaps:       &'a Swaps,
   pub punctuation: bool,
   pub capitals:    bool,
}

/// Trims the message, then runs the passes unless it holds a code block or does not
/// start with a letter, digit or underscore.
#[must_use]
pub fn fix(text: &str, passes: &Passes<'_>) -> String {
   let mut out = text.trim().to_owned();
   let starts_in_word = out.chars().next().is_some_and(|letter| letter.is_ascii_alphanumeric() || letter == '_');
   if out.contains("```") || !starts_in_word {
      return out;
   }
   out = swap_words(&out, passes.swaps);
   if passes.punctuation {
      out = punctuate(&out);
   }
   if passes.capitals {
      out = capitalise(&out);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn swaps() -> Swaps {
      Swaps::new(Swaps::parse("teh=the, dont=don't\nu = you"))
   }

   #[test]
   fn swaps_whole_words() {
      assert_eq!(swap_words("Teh cat, u know? tehx", &swaps()), "the cat, you know? tehx");
      assert_eq!(swap_words("I dont", &swaps()), "I don't");
      assert_eq!(swap_words("ünï u", &swaps()), "ünï you");
      assert_eq!(swaps().len(), 3);
   }

   #[test]
   fn punctuation() {
      assert_eq!(punctuate("hello"), "hello.");
      assert_eq!(punctuate("hello!"), "hello!");
      assert_eq!(punctuate("see https://x.y/a"), "see https://x.y/a");
   }

   #[test]
   fn capitals() {
      assert_eq!(capitalise("hi. there!yes ?  ok"), "Hi. There!Yes ?  Ok");
      assert_eq!(capitalise("https://x.y"), "https://x.y");
      assert_eq!(capitalise("see https://a.b/c. next"), "See https://a.b/c. Next");
   }

   #[test]
   fn whole_fix() {
      let swaps = swaps();
      let passes = Passes { swaps: &swaps, punctuation: true, capitals: true };
      assert_eq!(fix("  teh end ", &passes), "The end.");
      assert_eq!(fix("```code```", &passes), "```code```");
      assert_eq!(fix(":) hi", &passes), ":) hi");
      let none = Passes { swaps: &Swaps::default(), punctuation: false, capitals: false };
      assert_eq!(fix(" teh ", &none), "teh");
   }
}
