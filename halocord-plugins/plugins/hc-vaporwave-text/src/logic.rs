//! Fullwidth lettering, with no Sunbird calls, so it tests on the host.

/// `text` with every printable ASCII character turned into its fullwidth form, and spaces
/// into ideographic spaces.
#[must_use]
pub fn fullwidth(text: &str) -> String {
   text
      .chars()
      .map(|letter| {
         match letter {
            ' ' => '\u{3000}',
            '!'..='~' => char::from_u32(u32::from(letter) + 0xFEE0).unwrap_or(letter),
            _ => letter,
         }
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn widens_ascii() {
      assert_eq!(fullwidth("aesthetic"), "ａｅｓｔｈｅｔｉｃ");
      assert_eq!(fullwidth("A 1!"), "Ａ\u{3000}１！");
   }

   #[test]
   fn leaves_the_rest() {
      assert_eq!(fullwidth("é🎉"), "é🎉");
   }
}
