//! Small caps lettering, with no Sunbird calls, so it tests on the host.

/// The small capital for each of `a` to `z`. Unicode has none for `q` and `x`, so they stay.
const CAPS: [char; 26] = [
   'ᴀ', 'ʙ', 'ᴄ', 'ᴅ', 'ᴇ', 'ꜰ', 'ɢ', 'ʜ', 'ɪ', 'ᴊ', 'ᴋ', 'ʟ', 'ᴍ', 'ɴ', 'ᴏ', 'ᴘ', 'q', 'ʀ', 'ꜱ', 'ᴛ',
   'ᴜ', 'ᴠ', 'ᴡ', 'x', 'ʏ', 'ᴢ',
];

/// `text` lower-cased, with every letter from `a` to `z` turned into its small capital.
#[must_use]
pub fn small_caps(text: &str) -> String {
   text
      .to_lowercase()
      .chars()
      .map(|letter| {
         if letter.is_ascii_lowercase() {
            CAPS[usize::from(letter as u8 - b'a')]
         } else {
            letter
         }
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn letters_become_small_capitals() {
      assert_eq!(small_caps("Small Caps"), "ꜱᴍᴀʟʟ ᴄᴀᴘꜱ");
   }

   #[test]
   fn q_has_no_stray_space() {
      assert_eq!(small_caps("quiz"), "qᴜɪᴢ");
   }

   #[test]
   fn other_text_stays() {
      assert_eq!(small_caps("1, 2! 🎉"), "1, 2! 🎉");
   }
}
