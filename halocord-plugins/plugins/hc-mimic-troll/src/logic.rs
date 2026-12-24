//! The content filter and template. Kept free of the SDK so it tests on the host.
//!
//! A port of the original filter: look-alike letters are folded to Latin, the
//! rest is lowered and stripped to words, then blocked terms are matched plain,
//! leet-folded, spaced out and as prefixes, with age patterns on top. One term
//! in the original list is written here with a letter escape.

use std::fmt::Write as _;

/// The built-in blocked terms, as the original list had them.
pub const BLOCKED: [&str; 33] = [
   "underage", "under age", "minor", "child", "kid", "young", "teen", "teenager", "cp", "c p", "child porn",
   "childporn", "loli", "shota", "pedo", "pedophile", "im underage", "i'm underage", "i am underage", "13", "14",
   "15", "16", "years old", "yo ", " yo", "age verification", "jailbait", "12", "11", "10", "illegal", "drugs",
];

/// More blocked terms appended after [`BLOCKED`].
pub const BLOCKED_MORE: [&str; 7] = [
   "weapons", "harm", "suicide", "self harm", "n\u{69}gger", "sped", "kys",
];

/// Look-alike letters folded to a Latin letter, or removed.
#[must_use]
pub fn folded(letter: char) -> Option<char> {
   let small = (letter, [
      ('\u{0430}', 'a'), ('\u{0435}', 'e'), ('\u{043E}', 'o'), ('\u{0440}', 'p'), ('\u{0441}', 'c'),
      ('\u{0443}', 'y'), ('\u{0445}', 'x'), ('\u{0410}', 'a'), ('\u{0412}', 'b'), ('\u{0415}', 'e'),
      ('\u{041A}', 'k'), ('\u{041C}', 'm'), ('\u{041D}', 'n'), ('\u{041E}', 'o'), ('\u{0420}', 'p'),
      ('\u{0421}', 'c'), ('\u{0422}', 't'), ('\u{0425}', 'x'), ('\u{03B1}', 'a'), ('\u{03B2}', 'b'),
      ('\u{03B3}', 'y'), ('\u{03B4}', 'd'), ('\u{03B5}', 'e'), ('\u{03B6}', 'z'), ('\u{03B7}', 'n'),
      ('\u{03B8}', 'o'), ('\u{03B9}', 'i'), ('\u{03BA}', 'k'), ('\u{03BB}', 'l'), ('\u{03BC}', 'm'),
      ('\u{03BD}', 'v'), ('\u{03BE}', 'x'), ('\u{03BF}', 'o'), ('\u{03C0}', 'n'), ('\u{03C1}', 'p'),
      ('\u{03C3}', 's'), ('\u{03C4}', 't'), ('\u{03C5}', 'y'), ('\u{03C6}', 'f'), ('\u{03C7}', 'x'),
      ('\u{03C8}', 'y'), ('\u{03C9}', 'w'), ('\u{0391}', 'a'), ('\u{0392}', 'b'), ('\u{0395}', 'e'),
      ('\u{0397}', 'n'), ('\u{0399}', 'i'), ('\u{039A}', 'k'), ('\u{039C}', 'm'), ('\u{039D}', 'n'),
      ('\u{039F}', 'o'), ('\u{03A1}', 'p'), ('\u{03A4}', 't'), ('\u{03A7}', 'x'), ('\u{0396}', 'z'),
      ('0', 'o'), ('1', 'i'), ('3', 'e'), ('4', 'a'), ('5', 's'), ('7', 't'), ('8', 'b'), ('@', 'a'),
      ('$', 's'), ('!', 'i'), ('|', 'l'),
   ]);
   if let Some((_, to)) = small.1.iter().find(|(from, _)| *from == small.0) {
      return Some(*to);
   }
   let code = letter as u32;
   if ('\u{1D41A}'..='\u{1D433}').contains(&letter) {
      return char::from_u32('a' as u32 + (code - 0x1D41A));
   }
   if ('\u{FF41}'..='\u{FF5A}').contains(&letter) {
      return char::from_u32('a' as u32 + (code - 0xFF41));
   }
   match letter {
      '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{2060}' => Some('\0'),
      '\u{00A0}' | '\u{2000}'..='\u{200A}' => Some(' '),
      _ => None,
   }
}

/// Lowered, look-alikes folded, everything but letters, digits and underscores
/// turned to spaces, runs of spaces collapsed.
#[must_use]
pub fn base_normalize(text: &str) -> String {
   let swapped = text.replace("()", "o").replace("[]", "o");
   let mut out = String::new();
   for letter in swapped.to_lowercase().chars() {
      // Digits stay digits here; the leet pass folds them. Folding them in
      // both passes turns "13" into "ie", which then matches inside words.
      if letter.is_ascii_digit() {
         out.push(letter);
         continue;
      }
      match folded(letter) {
         Some('\0') => {},
         Some(to) => out.push(to),
         None if letter.is_ascii_alphanumeric() || letter == '_' => out.push(letter),
         None => out.push(' '),
      }
   }
   out.split_whitespace().collect::<Vec<&str>>().join(" ")
}

/// The leet pass: digits and letter pairs folded.
#[must_use]
pub fn leet_normalize(text: &str) -> String {
   let mut out = String::new();
   let chars: Vec<char> = text.chars().collect();
   let mut at = 0;
   while at < chars.len() {
      let pair: String = chars[at..].iter().take(2).collect();
      if pair == "ph" {
         out.push('f');
         at += 2;
         continue;
      }
      if pair == "ck" {
         out.push('k');
         at += 2;
         continue;
      }
      out.push(match chars[at] {
         '0' => 'o',
         '1' => 'i',
         '3' => 'e',
         '4' => 'a',
         '5' => 's',
         '7' => 't',
         '8' => 'b',
         other => other,
      });
      at += 1;
   }
   out
}

fn first_number(text: &str) -> Option<u64> {
   let start = text.find(|letter: char| letter.is_ascii_digit())?;
   let digits: String = text[start..].chars().take_while(|letter| letter.is_ascii_digit()).collect();
   digits.parse().ok()
}

fn suspicious(base: &str) -> bool {
   if first_number(base).is_none_or(|n| !(6..18).contains(&n)) {
      return false;
   }
   let tokens: Vec<&str> = base.split(' ').collect();
   let trailing = tokens.last().is_some_and(|last| {
      !last.is_empty() && last.len() <= 2 && last.chars().all(|letter| letter.is_ascii_digit())
   });
   let has = |word: &str| tokens.iter().any(|token| token.contains(word));
   let before = |a: &str, b: &str| {
      tokens.iter().position(|token| token.contains(a)).is_some_and(|at| {
         tokens[at..].iter().any(|token| token.contains(b))
      })
   };
   let digit_somewhere = base.chars().any(|letter| letter.is_ascii_digit());
   let born_year = base.split(' ').any(|token| token.contains("born"))
      && base.split_whitespace().any(|token| token.len() == 4 && token.chars().all(|letter| letter.is_ascii_digit()));
   (trailing && (has("im") || before("i", "am")))
      || (digit_somewhere && has("years") && has("old"))
      || (digit_somewhere && base.contains("yo"))
      || before("age", tokens.iter().find(|token| token.chars().any(|letter| letter.is_ascii_digit())).unwrap_or(&""))
      || born_year
}

/// Whether `text` holds blocked content, with `custom` words added to the list.
#[must_use]
pub fn contains_blocked(text: &str, custom: &[String]) -> bool {
   let base = base_normalize(text);
   if base.is_empty() {
      return false;
   }
   let leet = leet_normalize(&base);
   let terms: Vec<String> = BLOCKED
      .iter()
      .copied()
      .chain(BLOCKED_MORE.iter().copied())
      .chain(custom.iter().map(String::as_str))
      .map(base_normalize)
      .filter(|term| !term.is_empty())
      .collect();
   if terms.iter().any(|term| base.contains(term.as_str()) || leet.contains(term.as_str())) {
      return true;
   }
   if terms.iter().any(|term| {
      let spaced = term.chars().map(|letter| letter.to_string()).collect::<Vec<String>>().join(" ");
      base.contains(&spaced) || leet.contains(&spaced)
   }) {
      return true;
   }
   if base.chars().count() >= 3 && terms.iter().any(|term| term.starts_with(&base)) {
      return true;
   }
   suspicious(&base)
}

/// The template with every `{mimic}` replaced by the message.
#[must_use]
pub fn templated(template: &str, content: &str) -> String {
   let template = if template.is_empty() { "{mimic}" } else { template };
   template.replace("{mimic}", content)
}

/// The delay, kept between 500 and 10000 milliseconds.
#[must_use]
#[expect(clippy::cast_sign_loss, reason = "clamped first")]
pub const fn delay_ms(value: f64) -> u64 {
   let value = if value.is_nan() { 1000.0 } else { value };
   let value = if value < 500.0 { 500.0 } else if value > 10_000.0 { 10_000.0 } else { value };
   value as u64
}

/// Remembers a processed message id, dropping the oldest past `most`. True when seen before.
pub fn remember(ids: &mut Vec<u64>, id: u64, most: usize) -> bool {
   if ids.contains(&id) {
      return true;
   }
   ids.push(id);
   while ids.len() > most.max(1) {
      ids.remove(0);
   }
   false
}

/// A JSON string for a request body, quoted.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", letter as u32);
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn blocks_plain_and_leet() {
      assert!(contains_blocked("you are a child", &[]));
      assert!(contains_blocked("ch1ld", &[]));
      assert!(contains_blocked("n1gger", &[]));
      assert!(!contains_blocked("hello there friend", &[]));
      assert!(!contains_blocked("this guy is fine", &[]));
      assert!(contains_blocked("turning 13 soon", &[]));
   }

   #[test]
   fn blocks_spaced_and_custom() {
      assert!(contains_blocked("c h i l d", &[]));
      assert!(contains_blocked("say the word", &["the word".to_owned()]));
      assert!(!contains_blocked("say the word", &[]));
   }

   #[test]
   fn template_fills() {
      assert_eq!(templated("{mimic}!!", "hi"), "hi!!");
      assert_eq!(templated("", "hi"), "hi");
      assert_eq!(templated("x", "hi"), "x");
   }

   #[test]
   fn delays_clamp_and_ids_cap() {
      assert_eq!(delay_ms(1000.0), 1000);
      assert_eq!(delay_ms(1.0), 500);
      assert_eq!(delay_ms(99_000.0), 10_000);
      let mut ids = Vec::new();
      assert!(!remember(&mut ids, 1, 2));
      assert!(remember(&mut ids, 1, 2));
      assert!(!remember(&mut ids, 2, 2));
      assert!(!remember(&mut ids, 3, 2));
      assert!(!remember(&mut ids, 1, 2));
   }
}
