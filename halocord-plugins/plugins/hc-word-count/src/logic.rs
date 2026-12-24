//! Counting words and characters. Kept free of the SDK so it tests on the host.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
   pub words: usize,
   pub chars: usize,
}

/// Words split on any whitespace, and characters as people see them, not bytes.
pub fn count(text: &str) -> Count {
   Count { words: text.split_whitespace().count(), chars: text.chars().count() }
}

/// `1 word` or `2 words`.
pub fn plural(count: usize, one: &str, many: &str) -> String {
   format!("{count} {}", if count == 1 { one } else { many })
}

/// The line under a message, or none when it has fewer than `least` words.
pub fn line(count: Count, least: usize, chars: bool) -> Option<String> {
   if count.words < least.max(1) {
      return None;
   }
   let words = plural(count.words, "word", "words");
   Some(if chars {
      format!("{words}, {}", plural(count.chars, "character", "characters"))
   } else {
      words
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn counts_words_and_characters() {
      assert_eq!(count("  hello   there\nfriend "), Count { words: 3, chars: 23 });
      assert_eq!(count("héllo"), Count { words: 1, chars: 5 });
      assert_eq!(count(""), Count { words: 0, chars: 0 });
   }

   #[test]
   fn short_messages_get_no_line() {
      let five = count("one two three four five");
      assert_eq!(line(five, 6, true), None);
      let six = count("one two three four five six");
      assert_eq!(line(six, 6, true).as_deref(), Some("6 words, 27 characters"));
      assert_eq!(line(six, 6, false).as_deref(), Some("6 words"));
   }

   #[test]
   fn singular_words() {
      assert_eq!(line(count("hi"), 0, true).as_deref(), Some("1 word, 2 characters"));
   }
}
