//! Reads one find and replace rule, with no Sunbird calls, so it tests on the host.

pub struct Rule {
   pub find:    String,
   pub replace: String,
   /// The message must hold this too, when it is set.
   pub only:    String,
   pub on:      bool,
}

impl Rule {
   #[must_use]
   pub fn applies(&self, message: &str) -> bool {
      self.on
         && !self.find.is_empty()
         && !self.replace.is_empty()
         && (self.only.is_empty() || message.contains(&self.only))
   }
}

/// The regex source and flag letters in `find`: the parts of `/source/flags`, or the plain text
/// with its special characters escaped.
#[must_use]
pub fn pattern(find: &str) -> (String, String) {
   if let Some((source, letters)) = find.strip_prefix('/').and_then(|rest| rest.rsplit_once('/'))
      && !source.is_empty()
      && letters.chars().all(|letter| letter.is_ascii_alphabetic())
   {
      return (source.to_owned(), letters.to_ascii_lowercase());
   }
   let mut source = String::with_capacity(find.len());
   for letter in find.chars() {
      if r".*+?^${}()|[]\/".contains(letter) {
         source.push('\\');
      }
      source.push(letter);
   }
   (source, String::new())
}

#[cfg(test)]
mod tests {
   use super::*;

   fn rule(find: &str, only: &str, on: bool) -> Rule {
      Rule {
         find: find.to_owned(),
         replace: "x".to_owned(),
         only: only.to_owned(),
         on,
      }
   }

   #[test]
   fn applies_when_on_and_included() {
      assert!(rule("a", "", true).applies("cab"));
      assert!(rule("a", "b", true).applies("cab"));
      assert!(!rule("a", "z", true).applies("cab"));
      assert!(!rule("a", "", false).applies("cab"));
      assert!(!rule("", "", true).applies("cab"));
   }

   #[test]
   fn reads_regex_and_plain_text() {
      assert_eq!(pattern("/a+b/i"), ("a+b".to_owned(), "i".to_owned()));
      assert_eq!(pattern("/a/b/"), ("a/b".to_owned(), String::new()));
      assert_eq!(pattern("1+1"), (r"1\+1".to_owned(), String::new()));
      assert_eq!(pattern("//"), (r"\/\/".to_owned(), String::new()));
      assert_eq!(pattern("/a/1"), (r"\/a\/1".to_owned(), String::new()));
   }
}
