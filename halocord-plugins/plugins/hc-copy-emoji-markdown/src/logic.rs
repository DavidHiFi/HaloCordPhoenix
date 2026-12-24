//! Finds emojis in a message's text and writes them as Discord markdown.

/// A custom emoji written `<:name:id>` or `<a:name:id>`.
#[derive(Debug, PartialEq, Eq)]
pub struct Custom<'a> {
   pub animated: bool,
   pub name:     &'a str,
   pub id:       &'a str,
}

impl Custom<'_> {
   /// The markdown, with a `~1` style suffix Discord adds to clashing names taken off, as the
   /// original does.
   #[must_use]
   pub fn markdown(&self) -> String {
      let name = match self.name.rsplit_once('~') {
         Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
         _ => self.name,
      };
      format!("<{}:{name}:{}>", if self.animated { "a" } else { "" }, self.id)
   }
}

fn is_name(text: &str) -> bool {
   !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'~')
}

/// Every custom emoji in `text`, in order.
#[must_use]
pub fn customs(text: &str) -> Vec<Custom<'_>> {
   let mut found = Vec::new();
   let mut rest = text;
   while let Some(open) = rest.find('<') {
      rest = &rest[open + 1..];
      let Some(close) = rest.find('>') else {
         break;
      };
      let inner = &rest[..close];
      let (animated, body) = match inner.strip_prefix("a:") {
         Some(body) => (true, body),
         None => match inner.strip_prefix(':') {
            Some(body) => (false, body),
            None => continue,
         },
      };
      let Some((name, id)) = body.split_once(':') else {
         continue;
      };
      if is_name(name) && (15..=21).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) {
         found.push(Custom { animated, name, id });
         rest = &rest[close + 1..];
      }
   }
   found
}

const fn pictographic(c: char) -> bool {
   matches!(c as u32,
      0x1F1E6..=0x1F1FF // regional indicators, for flags
      | 0x1F300..=0x1FAFF
      | 0x2600..=0x27BF
      | 0x2B00..=0x2BFF
      | 0x2190..=0x21FF
      | 0x2300..=0x23FF
      | 0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x3030 | 0x303D | 0x3297 | 0x3299)
}

const fn regional(c: char) -> bool {
   matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

/// Whether `c` makes a flag with the lone regional indicator in `current`.
fn flag_pair(current: &str, c: char) -> bool {
   let mut chars = current.chars();
   regional(c) && matches!((chars.next(), chars.next()), (Some(first), None) if regional(first))
}

const fn joiner(c: char) -> bool {
   matches!(c as u32, 0x200D | 0xFE0F | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F)
}

/// The standard emojis in `text` as their characters, keeping joined sequences together.
#[must_use]
pub fn standard(text: &str) -> Vec<String> {
   let mut found: Vec<String> = Vec::new();
   let mut current = String::new();
   let mut joined = false;
   for c in text.chars() {
      if pictographic(c) && (current.is_empty() || joined || flag_pair(&current, c)) {
         current.push(c);
         joined = false;
      } else if !current.is_empty() && joiner(c) {
         current.push(c);
         joined = c == '\u{200D}';
      } else if pictographic(c) {
         found.push(std::mem::take(&mut current));
         current.push(c);
      } else if !current.is_empty() {
         found.push(std::mem::take(&mut current));
         joined = false;
      }
   }
   if !current.is_empty() {
      found.push(current);
   }
   found
}

/// What to copy from a message: its custom emojis, or, with `unicode` on and none found, its
/// standard emojis as characters.
#[must_use]
pub fn copy_text(text: &str, unicode: bool) -> Option<String> {
   let custom: Vec<String> = customs(text).iter().map(Custom::markdown).collect();
   if !custom.is_empty() {
      return Some(custom.join(" "));
   }
   if !unicode {
      return None;
   }
   let plain = standard(text);
   (!plain.is_empty()).then(|| plain.join(" "))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_custom_emojis() {
      let text = "hi <:blobcatcozy:1026533070955872337> and <a:party~1:123456789012345678>!";
      assert_eq!(
         copy_text(text, true).as_deref(),
         Some("<:blobcatcozy:1026533070955872337> <a:party:123456789012345678>")
      );
   }

   #[test]
   fn skips_mentions_and_bad_ids() {
      assert!(customs("<@123456789012345678> <:x:12> <#123456789012345678>").is_empty());
   }

   #[test]
   fn standard_emojis_when_asked() {
      assert_eq!(copy_text("look 👽 ok", true).as_deref(), Some("👽"));
      assert_eq!(copy_text("look 👽 ok", false), None);
   }

   #[test]
   fn keeps_joined_sequences() {
      assert_eq!(standard("👩\u{200D}💻 🇦🇺"), ["👩\u{200D}💻", "🇦🇺"]);
      assert_eq!(standard("👍🏽"), ["👍🏽"]);
   }

   #[test]
   fn nothing_to_copy() {
      assert_eq!(copy_text("plain text", true), None);
   }
}
