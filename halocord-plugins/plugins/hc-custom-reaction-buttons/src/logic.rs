//! Reads the emoji list and turns each into the form a reaction request needs, with no Sunbird
//! calls, so it tests on the host.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
   /// What the menu row shows.
   pub label: String,
   /// The reaction path piece, already link-safe.
   pub path:  String,
}

fn encode(text: &str) -> String {
   let mut out = String::new();
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b':') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// One emoji: a plain emoji like 👍, a server emoji written `<:name:id>` or `<a:name:id>`, or
/// `name:id`.
#[must_use]
pub fn emoji(text: &str) -> Option<Emoji> {
   let text = text.trim();
   if text.is_empty() {
      return None;
   }
   let inner = text.strip_prefix('<').and_then(|rest| rest.strip_suffix('>'));
   let custom = inner.map(|inner| inner.trim_start_matches("a:").trim_start_matches(':')).or_else(|| {
      // `name:id` with a numeric id.
      let (name, id) = text.split_once(':')?;
      (!name.is_empty() && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then_some(text)
   });
   if let Some(custom) = custom {
      let (name, id) = custom.split_once(':')?;
      if name.is_empty() || id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
         return None;
      }
      return Some(Emoji {
         label: format!(":{name}:"),
         path:  encode(&format!("{name}:{id}")),
      });
   }
   // A plain emoji has no letters or digits of its own (keycaps aside).
   if text.chars().any(char::is_alphabetic) || text.chars().count() > 12 {
      return None;
   }
   Some(Emoji {
      label: text.to_owned(),
      path:  encode(text),
   })
}

/// Every emoji in `list`, split by new lines, commas or spaces, first copy only.
#[must_use]
pub fn emojis(list: &str) -> Vec<Emoji> {
   let mut out: Vec<Emoji> = Vec::new();
   for part in list.split(|letter: char| letter == ',' || letter.is_whitespace()) {
      if let Some(found) = emoji(part)
         && !out.iter().any(|old| old.path == found.path)
      {
         out.push(found);
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_each_kind() {
      assert_eq!(emoji("👍").map(|e| e.path), Some("%F0%9F%91%8D".to_owned()));
      assert_eq!(emoji("<:pog:123>").map(|e| (e.label, e.path)), Some((":pog:".to_owned(), "pog:123".to_owned())));
      assert_eq!(emoji("<a:dance:45>").map(|e| e.path), Some("dance:45".to_owned()));
      assert_eq!(emoji("blob:9").map(|e| e.path), Some("blob:9".to_owned()));
      assert_eq!(emoji("hello"), None);
      assert_eq!(emoji("<:bad:x>"), None);
   }

   #[test]
   fn lists_skip_repeats() {
      let list = emojis("👍, ❤️\n👍 <:pog:1>");
      assert_eq!(list.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), vec!["👍", "❤️", ":pog:"]);
   }
}
