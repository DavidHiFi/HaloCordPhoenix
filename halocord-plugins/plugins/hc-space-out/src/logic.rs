//! Letter spacing, with no Sunbird calls, so it tests on the host.

/// `text` with `separator` between every character. Emoji and accented letters stay whole.
#[must_use]
pub fn space_out(text: &str, separator: &str) -> String {
   let mut out = String::with_capacity(text.len() * (separator.len() + 1));
   for (at, letter) in text.chars().enumerate() {
      if at > 0 {
         out.push_str(separator);
      }
      out.push(letter);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn spaces_each_letter() {
      assert_eq!(space_out("puts", " "), "p u t s");
   }

   #[test]
   fn keeps_emoji_whole() {
      assert_eq!(space_out("a🎉b", " "), "a 🎉 b");
   }

   #[test]
   fn empty_and_custom_gap() {
      assert_eq!(space_out("", " "), "");
      assert_eq!(space_out("ab", "-"), "a-b");
   }
}
