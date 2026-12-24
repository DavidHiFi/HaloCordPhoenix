//! The text changes behind /annoil, /clap and /bold, with no Sunbird calls, so they test on the
//! host.

/// Discord's limit on one message's length.
pub const LIMIT: usize = 2000;

/// Each letter in its own spoiler, so the reader has to click every one. Spaces stay plain.
#[must_use]
pub fn annoil(text: &str) -> String {
   text
      .chars()
      .map(|letter| if letter.is_whitespace() { letter.to_string() } else { format!("||{letter}||") })
      .collect()
}

/// The words with a clap between each.
#[must_use]
pub fn clap(text: &str, between: &str) -> String {
   text.split_whitespace().collect::<Vec<_>>().join(&format!(" {between} "))
}

/// Letters and digits swapped for Unicode's bold maths letters. Everything else stays.
#[must_use]
pub fn bold(text: &str) -> String {
   text
      .chars()
      .map(|letter| {
         let base = match letter {
            'A'..='Z' => Some((0x1D400, 'A')),
            'a'..='z' => Some((0x1D41A, 'a')),
            '0'..='9' => Some((0x1D7CE, '0')),
            _ => None,
         };
         base
            .and_then(|(start, first)| char::from_u32(start + (letter as u32 - first as u32)))
            .unwrap_or(letter)
      })
      .collect()
}

/// Why `text` can't go out, if it can't.
#[must_use]
pub fn problem(text: &str) -> Option<String> {
   if text.trim().is_empty() {
      return Some("Nothing to send".to_owned());
   }
   let length = text.encode_utf16().count();
   (length > LIMIT)
      .then(|| format!("That comes to {length} characters, over Discord's {LIMIT}. Try fewer words"))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn annoil_spoils_each_letter() {
      assert_eq!(annoil("hi u"), "||h||||i|| ||u||");
   }

   #[test]
   fn clap_goes_between_words() {
      assert_eq!(clap("  this is   fine ", "👏"), "this 👏 is 👏 fine");
      assert_eq!(clap("one", "👏"), "one");
   }

   #[test]
   fn bold_swaps_letters_and_digits_only() {
      assert_eq!(bold("Ab9!"), "\u{1D400}\u{1D41B}\u{1D7D7}!");
      assert_eq!(bold("é"), "é");
   }

   #[test]
   fn problem_catches_empty_and_long() {
      assert!(problem("  ").is_some());
      assert!(problem("ok").is_none());
      assert!(problem(&annoil(&"a".repeat(401))).is_some());
   }
}
