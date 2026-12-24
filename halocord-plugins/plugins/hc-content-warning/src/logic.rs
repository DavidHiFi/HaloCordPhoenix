//! Which messages carry a trigger word, and how their text is hidden.

/// Most trigger words read from the settings box.
pub const MOST_WORDS: usize = 200;

/// One trigger word or phrase per line, blank lines skipped, up to `MOST_WORDS`.
pub fn words(text: &str) -> Vec<String> {
   let mut list: Vec<String> = Vec::new();
   for word in text.lines().map(str::trim).filter(|word| !word.is_empty()) {
      if list.len() == MOST_WORDS {
         break;
      }
      if !list.iter().any(|kept| kept == word) {
         list.push(word.to_owned());
      }
   }
   list
}

/// Whether `content` holds any word, matched as plain text like the original.
pub fn triggered(content: &str, words: &[String], ignore_case: bool) -> bool {
   if ignore_case {
      let content = content.to_lowercase();
      words.iter().any(|word| content.contains(&word.to_lowercase()))
   } else {
      words.iter().any(|word| content.contains(word.as_str()))
   }
}

/// The whole text under one spoiler. Spoiler bars already in it are taken out so they cannot end
/// the cover early, and text already covered whole is left alone.
pub fn cover(content: &str) -> Option<String> {
   let trimmed = content.trim();
   if trimmed.is_empty() {
      return None;
   }
   let inner = trimmed.strip_prefix("||").and_then(|rest| rest.strip_suffix("||"));
   if inner.is_some_and(|inner| !inner.contains("||")) {
      return None;
   }
   Some(format!("||{}||", trimmed.replace("||", "")))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_words() {
      assert_eq!(words("  spider\n\nspider\nclown car \n"), vec!["spider".to_owned(), "clown car".to_owned()]);
      let many: String = (0..300).map(|n| format!("w{n}\n")).collect();
      assert_eq!(words(&many).len(), MOST_WORDS);
   }

   #[test]
   fn matches_like_the_original() {
      let list = words("Spider\n.*");
      assert!(triggered("a Spider here", &list, false));
      assert!(!triggered("a spider here", &list, false));
      assert!(triggered("a spider here", &list, true));
      assert!(triggered("literally .* this", &list, false));
      assert!(!triggered("anything", &list, false));
      assert!(!triggered("anything", &[], true));
   }

   #[test]
   fn covers_text_once() {
      assert_eq!(cover("big spider"), Some("||big spider||".to_owned()));
      assert_eq!(cover("a ||b|| c"), Some("||a b c||".to_owned()));
      assert_eq!(cover("||already||"), None);
      assert_eq!(cover("||a|| and ||b||"), Some("||a and b||".to_owned()));
      assert_eq!(cover("   "), None);
   }
}
