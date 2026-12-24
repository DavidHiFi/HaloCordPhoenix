//! Turns typed text into full-width letters, with no Sunbird calls, so it tests on the host.

/// What to leave as typed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keep {
   /// Mentions, custom emoji, channels and timestamps, all written `<...>`.
   pub tags:  bool,
   /// Web links.
   pub links: bool,
   /// `code` and ```code blocks```.
   pub code:  bool,
}

/// One printable ASCII letter as its full-width form. A space becomes the wide ideographic space.
#[must_use]
pub fn wide(letter: char) -> char {
   match letter {
      ' ' => '\u{3000}',
      '!'..='~' => char::from_u32(letter as u32 + 0xFEE0).unwrap_or(letter),
      _ => letter,
   }
}

/// Length in bytes of the part at the start of `rest` that must stay as typed.
fn kept(rest: &str, keep: Keep) -> Option<usize> {
   if keep.code && rest.starts_with("```") {
      return Some(rest[3..].find("```").map_or(rest.len(), |end| end + 6));
   }
   if keep.code && rest.starts_with('`') {
      return Some(rest[1..].find('`').map_or(rest.len(), |end| end + 2));
   }
   if keep.tags && rest.starts_with('<') {
      let end = rest.find('>')?;
      let inside = &rest[1..end];
      let tag = !inside.is_empty() && !inside.contains(char::is_whitespace);
      return tag.then_some(end + 1);
   }
   if keep.links && (rest.starts_with("https://") || rest.starts_with("http://")) {
      return Some(rest.find(char::is_whitespace).unwrap_or(rest.len()));
   }
   None
}

/// `text` in full-width letters, or `None` when nothing would change.
#[must_use]
pub fn vaporwave(text: &str, keep: Keep) -> Option<String> {
   let mut out = String::with_capacity(text.len() * 3);
   let mut at = 0;
   while at < text.len() {
      let rest = &text[at..];
      if let Some(length) = kept(rest, keep) {
         out.push_str(&rest[..length]);
         at += length;
         continue;
      }
      let letter = rest.chars().next()?;
      out.push(wide(letter));
      at += letter.len_utf8();
   }
   (out != text).then_some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Keep = Keep {
      tags:  true,
      links: true,
      code:  true,
   };

   #[test]
   fn widens_ascii_and_spaces() {
      assert_eq!(vaporwave("Hi 5!", Keep::default()).as_deref(), Some("Ｈｉ\u{3000}５！"));
   }

   #[test]
   fn leaves_tags_links_and_code() {
      assert_eq!(
         vaporwave("a <@123> https://x.y/z `b` c", ALL).as_deref(),
         Some("ａ\u{3000}<@123>\u{3000}https://x.y/z\u{3000}`b`\u{3000}ｃ")
      );
      assert_eq!(vaporwave("```x y```", ALL), None);
   }

   #[test]
   fn a_lone_angle_bracket_is_widened() {
      assert_eq!(vaporwave("1 < 2", ALL).as_deref(), Some("１\u{3000}＜\u{3000}２"));
   }

   #[test]
   fn other_letters_stay() {
      assert_eq!(vaporwave("été", Keep::default()).as_deref(), Some("éｔé"));
      assert_eq!(vaporwave("ок", Keep::default()), None);
   }
}
