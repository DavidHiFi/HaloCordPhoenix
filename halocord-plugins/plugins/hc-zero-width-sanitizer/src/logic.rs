//! Finds and takes out characters that show as nothing.

/// What counts as hidden, from TestCord's ZeroWidthSanitizer.
fn hidden(c: char) -> bool {
   matches!(
      c,
      '\u{00AD}'
         | '\u{200B}'..='\u{200F}'
         | '\u{202A}'..='\u{202E}'
         | '\u{2060}'..='\u{2064}'
         | '\u{206A}'..='\u{206F}'
         | '\u{FEFF}'
   )
}

/// Blank fillers people use to hide text or make empty names.
fn filler(c: char) -> bool {
   matches!(c, '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{3164}' | '\u{FFA0}')
}

/// Characters that can sit either side of the joiner inside an emoji.
fn emoji_part(c: char) -> bool {
   matches!(
      c,
      '\u{00A9}'
         | '\u{00AE}'
         | '\u{203C}'
         | '\u{2049}'
         | '\u{20E3}'
         | '\u{2122}'
         | '\u{2139}'
         | '\u{2190}'..='\u{2BFF}'
         | '\u{FE0F}'
         | '\u{1F000}'..='\u{1FAFF}'
         | '\u{E0020}'..='\u{E007F}'
   )
}

#[derive(Clone, Copy)]
pub struct Rules {
   /// Leave the joiner that glues emoji such as a family together.
   pub keep_emoji: bool,
   /// Also take out blank fillers.
   pub fillers:    bool,
}

/// The text with hidden characters taken out, or None when there were none.
pub fn clean(text: &str, rules: Rules) -> Option<String> {
   let chars: Vec<char> = text.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut changed = false;
   for (at, &c) in chars.iter().enumerate() {
      let drop = if c == '\u{200D}' && rules.keep_emoji {
         let before = at.checked_sub(1).and_then(|i| chars.get(i)).copied();
         let after = chars.get(at + 1).copied();
         !(before.is_some_and(emoji_part) && after.is_some_and(emoji_part))
      } else {
         hidden(c) || (rules.fillers && filler(c))
      };
      if drop {
         changed = true;
      } else {
         out.push(c);
      }
   }
   changed.then_some(out)
}

/// `text` as a JSON string.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Rules = Rules {
      keep_emoji: true,
      fillers:    false,
   };

   #[test]
   fn quotes_json() {
      assert_eq!(quote("a\"b\\c\nd\u{1}"), r#""a\"b\\c\nd\u0001""#);
   }

   #[test]
   fn takes_out_zero_width_spaces() {
      assert_eq!(clean("he\u{200B}llo\u{FEFF}", ALL).as_deref(), Some("hello"));
   }

   #[test]
   fn takes_out_direction_marks() {
      assert_eq!(clean("\u{202E}abc\u{200E}", ALL).as_deref(), Some("abc"));
   }

   #[test]
   fn clean_text_is_none() {
      assert_eq!(clean("plain words", ALL), None);
   }

   #[test]
   fn keeps_the_joiner_inside_a_family() {
      let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
      assert_eq!(clean(family, ALL), None);
   }

   #[test]
   fn keeps_the_joiner_after_a_variation_selector() {
      let flag = "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}";
      assert_eq!(clean(flag, ALL), None);
   }

   #[test]
   fn joiner_between_letters_goes() {
      assert_eq!(clean("a\u{200D}b", ALL).as_deref(), Some("ab"));
   }

   #[test]
   fn joiner_goes_when_asked() {
      let rules = Rules {
         keep_emoji: false,
         ..ALL
      };
      assert_eq!(clean("\u{1F468}\u{200D}\u{1F469}", rules).as_deref(), Some("\u{1F468}\u{1F469}"));
   }

   #[test]
   fn fillers_only_when_asked() {
      assert_eq!(clean("a\u{3164}b", ALL), None);
      let rules = Rules {
         fillers: true,
         ..ALL
      };
      assert_eq!(clean("a\u{3164}b", rules).as_deref(), Some("ab"));
   }
}
