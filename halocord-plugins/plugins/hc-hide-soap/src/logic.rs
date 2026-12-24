//! What counts as Hebrew text, and who is on the hide list. Kept free of the SDK
//! so it tests on the host. The word lists are the original plugin's.

/// Common Hebrew words as written in Latin letters.
pub const LATIN: [&str; 32] = [
   "shalom", "todah", "barruch", "hashem", "adonai", "amen", "shabbat", "kabbalah", "mitzvah", "torah",
   "talmud", "kippah", "tzitzit", "menorah", "mezuzah", "synagogue", "rabbi", "kosher", "pesach", "hanukkah",
   "yom kippur", "rosh hashanah", "bar mitzvah", "bracha", "daven", "minyan", "siddur", "challah", "matzah",
   "seder", "haggadah", "tefillin",
];

/// Common Hebrew words in Hebrew letters, matched as plain text inside the message.
pub const HEBREW: [&str; 18] = [
   "מה שלומך", "שלום", "תודה", "ברוך", "השם", "אמן", "\u{05E9}\u{05D1}\u{05EA}", "קבלה", "מצווה", "תורה", "\u{05EA}\u{05DC}\u{05DE}\u{05D5}\u{05D3}", "כיפה",
   "מנורה", "מזוזה", "רב", "כושר", "פסח", "חנוכה",
];

/// Whether `letter` is in the Hebrew block (U+0590 to U+05FF).
#[must_use]
pub fn is_hebrew_letter(letter: char) -> bool {
   ('\u{0590}'..='\u{05FF}').contains(&letter)
}

/// Whether `text` holds Hebrew letters.
#[must_use]
pub fn has_hebrew_letters(text: &str) -> bool {
   text.chars().any(is_hebrew_letter)
}

/// Whether `text` holds one of the `words` as whole words. With `exact_case` the
/// capitals must match as written; otherwise capitals are ignored.
#[must_use]
pub fn has_word(text: &str, words: &[&str], exact_case: bool) -> bool {
   let haystack = if exact_case { text.to_owned() } else { text.to_lowercase() };
   words.iter().any(|word| {
      let needle = if exact_case { (*word).to_owned() } else { word.to_lowercase() };
      let mut from = 0;
      while let Some(at) = haystack[from..].find(&needle) {
         let start = from + at;
         let end = start + needle.len();
         let before_ok = haystack[..start].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
         let after_ok = haystack[end..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
         if before_ok && after_ok {
            return true;
         }
         from = start + needle.len();
      }
      false
   })
}

/// Whether `text` should be hidden under the three Hebrew switches.
#[must_use]
pub fn is_hebrew_text(text: &str, letters: bool, words: bool, exact_case: bool) -> bool {
   (letters && has_hebrew_letters(text))
      || (words && (has_word(text, &LATIN, exact_case) || has_word(text, &HEBREW, true)))
}

/// User IDs from a settings list, split by commas or spaces.
#[must_use]
pub fn parse_ids(list: &str) -> Vec<u64> {
   list.split(|c: char| c == ',' || c.is_whitespace())
      .filter_map(|part| part.trim().parse().ok())
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sees_hebrew_letters() {
      assert!(has_hebrew_letters("שלום"));
      assert!(!has_hebrew_letters("hello"));
      assert!(is_hebrew_letter('\u{05D0}'));
      assert!(!is_hebrew_letter('a'));
   }

   #[test]
   fn sees_words() {
      assert!(has_word("say shalom to them", &LATIN, false));
      assert!(has_word("Shalom!", &LATIN, false));
      assert!(!has_word("Shalom!", &LATIN, true));
      assert!(has_word("yom kippur is soon", &LATIN, false));
      assert!(!has_word("shallower", &LATIN, false));
      assert!(has_word("אמר שלום היום", &HEBREW, true));
   }

   #[test]
   fn switches_gate_detection() {
      assert!(!is_hebrew_text("שלום", false, false, false));
      assert!(is_hebrew_text("שלום", true, false, false));
      assert!(is_hebrew_text("שלום חבר", false, true, false));
      assert!(!is_hebrew_text("hello there", true, true, false));
   }

   #[test]
   fn parses_id_lists() {
      assert_eq!(parse_ids("123, 456 789"), vec![123, 456, 789]);
      assert!(parse_ids("").is_empty());
      assert!(parse_ids("nope, also-nope").is_empty());
   }
}
