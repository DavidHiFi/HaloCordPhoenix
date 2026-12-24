//! LeetText's letter swaps, the same nine letters as TestCord's plugin.

/// Swaps a, e, i, o, s, t, b, g and l for their 1337 digits, upper or lower case.
#[must_use]
pub fn leet(text: &str) -> String {
   text
      .chars()
      .map(|letter| {
         match letter.to_ascii_lowercase() {
            'a' => '4',
            'e' => '3',
            'i' | 'l' => '1',
            'o' => '0',
            's' => '5',
            't' => '7',
            'b' => '8',
            'g' => '9',
            _ => letter,
         }
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn swaps_both_cases() {
      assert_eq!(leet("Leet Speak"), "1337 5p34k");
      assert_eq!(leet("BIG gals"), "819 9415");
   }

   #[test]
   fn keeps_everything_else() {
      assert_eq!(leet("xyz 123 🙂"), "xyz 123 🙂");
      assert_eq!(leet(""), "");
   }
}
