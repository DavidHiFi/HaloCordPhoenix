//! `TestCord` panel chords that can use `HaloCord`'s app-only shortcut API.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use crate::panel::{
   MAX_BUTTON_ID_LEN,
   MAX_BUTTON_IDS,
   valid_plugin_id,
};

/// Parses one shortcut into `TestCord` notation, such as `Ctrl+Shift+L`.
///
/// Split the result on `+` for the app-only shortcut API. The last part is
/// the key, and the preceding parts set the corresponding modifier flags.
/// A cleared assignment should be handled separately by the caller.
pub fn parse(input: &str) -> Result<String, &'static str> {
   if input.len() > 64 {
      return Err("Use one short key combination.");
   }
   let input = input.trim_matches([' ', '\t']);
   if input.is_empty() {
      return Err("Enter one shortcut.");
   }
   if input
      .bytes()
      .any(|byte| byte.is_ascii_control() && byte != b'\t')
   {
      return Err("Enter the shortcut on one line without control characters.");
   }

   let (modifiers, key) = input
      .rsplit_once('+')
      .ok_or("Use Ctrl, Alt or Ctrl+Shift with a key.")?;

   let (mut ctrl, mut alt, mut shift) = (false, false, false);
   for modifier in modifiers
      .split('+')
      .map(|part| part.trim_matches([' ', '\t']))
   {
      let present = match modifier.to_ascii_lowercase().as_str() {
         "ctrl" | "control" => &mut ctrl,
         "alt" => &mut alt,
         "shift" => &mut shift,
         "" => return Err("A shortcut has an empty part."),
         _ => return Err("Use only Ctrl, Alt or Shift before the key."),
      };
      if *present {
         return Err("Use each modifier only once.");
      }
      *present = true;
   }

   let prefix = match (ctrl, alt, shift) {
      (true, false, false) => "Ctrl",
      (false, true, false) => "Alt",
      (true, false, true) => "Ctrl+Shift",
      _ => return Err("Use Ctrl, Alt or Ctrl+Shift as the modifiers."),
   };
   let key = match key.trim_matches([' ', '\t']).as_bytes() {
      [] => return Err("The shortcut is missing its key."),
      [byte] if byte.is_ascii_alphanumeric() => byte.to_ascii_uppercase(),
      _ => return Err("Use one ASCII letter or digit as the key."),
   };

   // Both dispatch paths handle ASCII letters. Shifted number keys can reach
   // the translated path as symbols and the legacy path as physical digits.
   match (prefix, key) {
      ("Ctrl+Shift", b'X') => return Err("Ctrl+Shift+X is reserved by HaloCord."),
      ("Ctrl+Shift", b'0'..=b'9') => return Err("Use a letter with Ctrl+Shift."),
      (
         "Ctrl",
         b'A' | b'B' | b'C' | b'D' | b'F' | b'H' | b'I' | b'U' | b'V' | b'X' | b'Y' | b'Z',
      )
      | ("Ctrl+Shift", b'A' | b'C' | b'V' | b'Y' | b'Z') => {
         return Err("This shortcut is reserved for editing or search.");
      },
      ("Ctrl", b'E' | b'G' | b'K' | b'N' | b'Q' | b'R' | b'S' | b'T' | b'W' | b'0'..=b'9')
      | ("Ctrl+Shift", b'D' | b'I' | b'M' | b'N' | b'U') => {
         return Err("This shortcut is reserved for client or window controls.");
      },
      _ => {},
   }

   Ok(format!("{prefix}+{}", char::from(key)))
}

/// Each action has one shortcut. Refuse ambiguous mappings rather than
/// running whichever plugin happened to load first.
#[must_use]
pub fn bindings(text: &str) -> Option<BTreeMap<String, String>> {
   if text.len() > MAX_BUTTON_IDS * (MAX_BUTTON_ID_LEN + 66) {
      return None;
   }
   let mut by_action = BTreeMap::new();
   let mut used = BTreeSet::new();
   for item in text
      .split([',', '\n'])
      .map(str::trim)
      .filter(|s| !s.is_empty())
   {
      let (id, chord) = item.split_once('=')?;
      let id = match id.trim() {
         "hc-stereo-mode" => "hc-stereo-loader",
         id => id,
      };
      let chord = parse(chord).ok()?;
      if !valid_plugin_id(id)
         || by_action.len() == MAX_BUTTON_IDS
         || !used.insert(chord.clone())
         || by_action.insert(id.to_owned(), chord).is_some()
      {
         return None;
      }
   }
   Some(by_action)
}

#[must_use]
pub fn encode(buttons: &BTreeMap<String, String>) -> String {
   buttons
      .iter()
      .map(|(id, chord)| format!("{id}={chord}"))
      .collect::<Vec<_>>()
      .join(", ")
}

/// A menu, not a global key recorder. Only offer the combinations that
/// round-trip through the same parser as an imported `TestCord` profile.
pub fn available() -> impl Iterator<Item = String> {
   ["Ctrl", "Alt", "Ctrl+Shift"]
      .into_iter()
      .flat_map(|prefix| {
         ('A'..='Z')
            .chain('0'..='9')
            .filter_map(move |key| parse(&format!("{prefix}+{key}")).ok())
      })
}

#[cfg(test)]
mod mapping_tests {
   use super::*;

   #[test]
   fn saved_shortcuts_are_unambiguous_and_have_canonical_keys() {
      let entries = bindings("hc-stereo-mode=alt+t, one=shift+ctrl+f").unwrap();
      assert_eq!(encode(&entries), "hc-stereo-loader=Alt+T, one=Ctrl+Shift+F");
      assert_eq!(bindings(&encode(&entries)), Some(entries));
      assert_eq!(bindings(""), Some(BTreeMap::new()));
      for invalid in [
         "first=Alt+P, second=ALT+p",
         "one=Alt+P, one=Alt+Y",
         "hc-stereo-mode=Alt+R, hc-stereo-loader=Alt+P",
         "a/b=Alt+Y",
         "a=Alt+Y,broken",
         "a=Ctrl+C",
      ] {
         assert_eq!(bindings(invalid), None, "{invalid}");
      }
   }

   #[test]
   fn every_menu_choice_round_trips() {
      let keys: BTreeSet<_> = available().collect();
      assert_eq!(keys.len(), available().count());
      assert!(keys.contains("Alt+K"));
      assert!(!keys.contains("Ctrl+Shift+X"));
      for key in &keys {
         assert_eq!(&parse(key).unwrap(), key);
      }
   }
}

#[cfg(test)]
mod tests {
   use super::parse;

   #[test]
   fn normalises_supported_chords_and_round_trips() {
      for (input, expected) in [
         ("ctrl+j", "Ctrl+J"),
         (" \tAlT + m ", "Alt+M"),
         ("Alt+4", "Alt+4"),
         ("  SHIFT + control + l ", "Ctrl+Shift+L"),
      ] {
         assert_eq!(parse(input).as_deref(), Ok(expected), "{input:?}");
         assert_eq!(parse(expected).as_deref(), Ok(expected), "{expected:?}");
      }
   }

   #[test]
   fn rejects_missing_duplicate_and_unsupported_modifiers() {
      for input in [
         "",
         "J",
         "Shift+J",
         "Ctrl+Alt+J",
         "Alt+Shift+J",
         "Ctrl+Alt+Shift+J",
         "Ctrl+Control+J",
         "Alt+alt+J",
         "Ctrl+Shift+Shift+J",
         "Meta+J",
         "Cmd+J",
         "AltGr+J",
         "Ctrl+Meta+J",
         "J+Ctrl",
      ] {
         assert!(parse(input).is_err(), "{input:?}");
      }
   }

   #[test]
   fn rejects_lossy_or_malformed_chords() {
      for input in [
         "+Ctrl+J",
         "Ctrl++J",
         "Ctrl+J+",
         "Ctrl+ ",
         "Ctrl+J+L",
         "Ctrl+J, Alt+L",
         "Ctrl+KeyJ",
         "Alt+F4",
         "Ctrl+Space",
         "Alt+Enter",
         "Ctrl+é",
         "Ctrl+Ｊ",
         "Ctrl+Shift+!",
         "Ctrl+Shift+1",
         "Ctrl+J\n",
         "Ctrl+\0J",
      ] {
         assert!(parse(input).is_err(), "{input:?}");
      }
   }

   #[test]
   fn protects_editing_and_reserved_chords() {
      for input in [
         "Ctrl+A",
         "Ctrl+B",
         "Ctrl+C",
         "Ctrl+F",
         "Ctrl+I",
         "Ctrl+U",
         "Ctrl+V",
         "Ctrl+X",
         "Ctrl+Y",
         "Ctrl+Z",
         "Ctrl+Shift+V",
         "Ctrl+Shift+Z",
      ] {
         assert_eq!(
            parse(input),
            Err("This shortcut is reserved for editing or search.")
         );
      }
      for input in ["Ctrl+G", "Ctrl+R", "Ctrl+1", "Ctrl+Shift+M"] {
         assert_eq!(
            parse(input),
            Err("This shortcut is reserved for client or window controls.")
         );
      }
      assert_eq!(
         parse(" shift + CTRL + x "),
         Err("Ctrl+Shift+X is reserved by HaloCord.")
      );
   }
}
