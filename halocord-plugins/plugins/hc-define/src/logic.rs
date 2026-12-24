//! Shapes the dictionary lookup and its answer, with no Sunbird calls, so it tests on the host.

/// One sense of the word.
#[derive(Debug, Default)]
pub struct Meaning {
   pub kind:    String,
   pub meaning: String,
   pub example: Option<String>,
}

/// The free dictionary's address for `word`, or `None` when there is nothing to look up.
#[must_use]
pub fn lookup(word: &str) -> Option<String> {
   let word = word.trim();
   if word.is_empty() {
      return None;
   }
   let mut encoded = String::new();
   for byte in word.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         encoded.push(byte as char);
      } else {
         encoded.push_str(&format!("%{byte:02X}"));
      }
   }
   Some(format!("https://api.dictionaryapi.dev/api/v2/entries/en/{encoded}"))
}

/// The answer as it shows in chat, with at most `most` senses.
#[must_use]
pub fn answer(word: &str, phonetic: Option<&str>, meanings: &[Meaning], most: usize) -> String {
   let sound = phonetic.filter(|text| !text.is_empty()).map(|text| format!(" {text}"));
   let mut lines = vec![format!("📖 **{}**{}", word.trim(), sound.unwrap_or_default())];
   for meaning in meanings.iter().filter(|meaning| !meaning.meaning.is_empty()).take(most) {
      lines.push(format!("> *{}*: {}", meaning.kind, meaning.meaning));
      if let Some(example) = meaning.example.as_deref().filter(|text| !text.is_empty()) {
         lines.push(format!("> _e.g. {example}_"));
      }
   }
   if lines.len() == 1 {
      return format!("No definition found for **{}**.", word.trim());
   }
   lines.join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lookup_encodes_the_word() {
      assert_eq!(
         lookup(" ice cream ").as_deref(),
         Some("https://api.dictionaryapi.dev/api/v2/entries/en/ice%20cream")
      );
      assert_eq!(lookup("  "), None);
   }

   #[test]
   fn answer_lists_senses() {
      let meanings = [
         Meaning {
            kind:    "noun".into(),
            meaning: "A greeting".into(),
            example: Some("Hello, everyone.".into()),
         },
         Meaning {
            kind: "verb".into(),
            meaning: "To greet".into(),
            ..Meaning::default()
         },
      ];
      assert_eq!(
         answer("hello", Some("/həˈləʊ/"), &meanings, 1),
         "📖 **hello** /həˈləʊ/\n> *noun*: A greeting\n> _e.g. Hello, everyone._"
      );
      assert_eq!(answer("zzz", None, &[], 3), "No definition found for **zzz**.");
   }
}
