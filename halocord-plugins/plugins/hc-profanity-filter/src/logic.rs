//! ProfanityFilter's word removal, as in TestCord's plugin: whole words only, any case.

/// The filter words, lower-case, split by commas or new lines.
#[must_use]
pub fn words(list: &str) -> Vec<String> {
   list
      .split([',', '\n'])
      .map(|word| word.trim().to_lowercase())
      .filter(|word| !word.is_empty())
      .collect()
}

fn word_char(letter: char) -> bool {
   letter.is_ascii_alphanumeric() || letter == '_'
}

fn remove_word(text: &str, word: &str) -> String {
   let letters: Vec<char> = text.chars().collect();
   let target: Vec<char> = word.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut at = 0;
   while at < letters.len() {
      let end = at + target.len();
      let fits = end <= letters.len()
         && letters[at..end]
            .iter()
            .zip(&target)
            .all(|(have, want)| have.to_lowercase().eq(want.to_lowercase()));
      // `\b` sits between a word character and anything else.
      let edge = |left: Option<&char>, right: Option<&char>| {
         left.is_some_and(|letter| word_char(*letter)) != right.is_some_and(|letter| word_char(*letter))
      };
      let starts = edge(at.checked_sub(1).and_then(|index| letters.get(index)), letters.get(at));
      let ends = fits && edge(letters.get(end - 1), letters.get(end));
      if fits && starts && ends && !target.is_empty() {
         at = end;
         continue;
      }
      out.push(letters[at]);
      at += 1;
   }
   out
}

/// Removes each word, then tidies the gaps: runs of spaces or tabs become one space,
/// space before `, . ! ? ; :` goes, and the ends are trimmed.
#[must_use]
pub fn filter(text: &str, words: &[String]) -> String {
   if words.is_empty() {
      return text.to_owned();
   }
   let mut out = text.to_owned();
   for word in words {
      out = remove_word(&out, word);
   }
   let mut tidy = String::with_capacity(out.len());
   let mut letters = out.chars().peekable();
   while let Some(letter) = letters.next() {
      if letter.is_whitespace() {
         let mut run = String::from(letter);
         while let Some(next) = letters.peek().copied().filter(|next| next.is_whitespace()) {
            run.push(next);
            letters.next();
         }
         if letters.peek().is_some_and(|next| ",.!?;:".contains(*next)) {
            continue;
         }
         if run.chars().count() >= 2 && run.chars().all(|space| space == ' ' || space == '\t') {
            tidy.push(' ');
         } else {
            tidy.push_str(&run);
         }
         continue;
      }
      tidy.push(letter);
   }
   tidy.trim().to_owned()
}

/// What happens to a message.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
   /// Nothing to filter.
   Keep,
   /// Send this instead.
   Replace(String),
   /// Filtering left nothing and the duck is off: send nothing.
   Drop,
}

#[must_use]
pub fn outcome(text: &str, words: &[String], duck_on_empty: bool, duck: &str) -> Outcome {
   let filtered = filter(text, words);
   if filtered == text {
      return Outcome::Keep;
   }
   if filtered.is_empty() {
      return if duck_on_empty { Outcome::Replace(duck.to_owned()) } else { Outcome::Drop };
   }
   Outcome::Replace(filtered)
}

/// Reads a shortcut like `ctrl+alt+p` into its key and Ctrl, Shift and Alt.
#[must_use]
pub fn shortcut(text: &str) -> Option<(String, bool, bool, bool)> {
   let mut key = None;
   let (mut ctrl, mut shift, mut alt) = (false, false, false);
   for part in text.split('+').map(|part| part.trim().to_lowercase()) {
      match part.as_str() {
         "ctrl" | "control" => ctrl = true,
         "shift" => shift = true,
         "alt" => alt = true,
         "" => return None,
         other => key = Some(other.to_owned()),
      }
   }
   let key = key?;
   (ctrl || alt).then_some((key, ctrl, shift, alt))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn whole_words_only() {
      let list = words("darn, heck\nfrick");
      assert_eq!(filter("Darn it, HECK  yes darnit", &list), "it, yes darnit");
      assert_eq!(filter("well heck!", &list), "well!");
      assert_eq!(filter("a\tfrick\tb", &list), "a b");
   }

   #[test]
   fn empty_list_keeps() {
      assert_eq!(filter("darn", &[]), "darn");
      assert_eq!(outcome("darn", &[], true, ":duck:"), Outcome::Keep);
   }

   #[test]
   fn duck_or_drop() {
      let list = words("darn");
      assert_eq!(outcome("darn", &list, true, ":duck:"), Outcome::Replace(":duck:".to_owned()));
      assert_eq!(outcome(" darn ", &list, false, ":duck:"), Outcome::Drop);
      assert_eq!(outcome("hi", &list, true, ":duck:"), Outcome::Keep);
   }

   #[test]
   fn shortcuts() {
      assert_eq!(shortcut("Ctrl+Alt+P"), Some(("p".to_owned(), true, false, true)));
      assert_eq!(shortcut("shift+p"), None);
      assert_eq!(shortcut("ctrl+"), None);
   }
}
