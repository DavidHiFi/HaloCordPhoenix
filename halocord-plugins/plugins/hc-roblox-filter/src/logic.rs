//! Pure helpers for Roblox Filter, kept apart so they can be tested without the host.

/// `text` with every non-space character inside `spans` (byte ranges) turned into `*`.
pub fn asterisk(text: &str, spans: &[(usize, usize)]) -> String {
   let mut out = String::with_capacity(text.len());
   for (at, ch) in text.char_indices() {
      let inside = spans.iter().any(|&(start, end)| at >= start && at < end);
      out.push(if inside && !ch.is_whitespace() { '*' } else { ch });
   }
   out
}

/// `term` with regular expression symbols escaped, like JavaScript's usual `escapeRegExp`.
pub fn escape(term: &str) -> String {
   let mut out = String::with_capacity(term.len());
   for ch in term.chars() {
      if ".*+?^${}()|[]\\".contains(ch) {
         out.push('\\');
      }
      out.push(ch);
   }
   out
}

/// The categories in `found`, each once, in the order first seen.
pub fn unique<'a>(found: &[&'a str]) -> Vec<&'a str> {
   let mut out: Vec<&str> = Vec::new();
   for category in found {
      if !out.contains(category) {
         out.push(category);
      }
   }
   out
}

/// `text` without the override word and its space, when it starts with it.
pub fn strip_override<'a>(text: &'a str, word: &str) -> Option<&'a str> {
   let word = word.trim();
   if word.is_empty() {
      return None;
   }
   text.strip_prefix(word).and_then(|rest| rest.strip_prefix(' '))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn asterisks_keep_spaces() {
      assert_eq!(asterisk("say bad word now", &[(4, 12)]), "say *** **** now");
      assert_eq!(asterisk("é bad", &[(3, 6)]), "é ***");
   }

   #[test]
   fn escapes_symbols() {
      assert_eq!(escape("c|_|nt"), "c\\|_\\|nt");
      assert_eq!(escape("b!tch"), "b!tch");
      assert_eq!(escape("a.b*"), "a\\.b\\*");
   }

   #[test]
   fn categories_once_each() {
      assert_eq!(unique(&["A", "B", "A"]), vec!["A", "B"]);
   }

   #[test]
   fn override_word_is_taken_off() {
      assert_eq!(strip_override("!send hi", "!send"), Some("hi"));
      assert_eq!(strip_override("!sendhi", "!send"), None);
      assert_eq!(strip_override("hi", ""), None);
   }
}
