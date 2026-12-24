//! The pure parts of Better Plus Reacts: reading `+++:emoji:` and naming the reaction for Discord.

/// The emoji a plus message asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Emoji {
   /// A server emoji, as `<:name:id>` or `<a:name:id>`.
   Custom { name: String, id: u64 },
   /// A plain emoji character, like 👍.
   Unicode(String),
   /// A `:name:` the composer left as text, looked up among the server's emojis.
   Named(String),
}

/// How many messages back a plus message points, and its emoji, or none when `text` is not one.
/// `most` caps the plus signs counted.
#[must_use]
pub fn parse(text: &str, most: usize) -> Option<(usize, Emoji)> {
   let text = text.trim();
   let rest = text.trim_start_matches('+');
   let count = text.len() - rest.len();
   if count == 0 || count > most || rest.is_empty() {
      return None;
   }
   if let Some(inner) = rest.strip_prefix("<a:").or_else(|| rest.strip_prefix("<:")) {
      let (name, id) = inner.strip_suffix('>')?.split_once(':')?;
      return Some((count, Emoji::Custom { name: name.to_owned(), id: id.parse().ok()? }));
   }
   if let Some(name) = rest.strip_prefix(':').and_then(|rest| rest.strip_suffix(':')) {
      let good = !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '~' || ch == '-');
      return good.then(|| (count, Emoji::Named(name.to_owned())));
   }
   // A lone emoji: short, with no spaces and no plain letters or digits.
   let plain = rest.chars().any(|ch| ch.is_whitespace() || ch.is_ascii_alphanumeric() || ch == '+');
   (!plain && rest.len() <= 64).then(|| (count, Emoji::Unicode(rest.to_owned())))
}

/// `text` percent-encoded for a URL path.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The reaction part of Discord's reaction path, or none for a name not yet looked up.
#[must_use]
pub fn reaction(emoji: &Emoji) -> Option<String> {
   match emoji {
      Emoji::Custom { name, id } => Some(encode(&format!("{name}:{id}"))),
      Emoji::Unicode(text) => Some(encode(text)),
      Emoji::Named(_) => None,
   }
}

/// The lowest and highest message keys of `channel` in the client's cache, for a range query.
#[must_use]
pub fn bounds(channel: u64) -> (String, String) {
   (format!("{channel:020}:"), format!("{channel:020};"))
}

/// The message id at the end of a `<channel>:<message>` cache key.
#[must_use]
pub fn message_id(key: &str) -> Option<u64> {
   key.split_once(':')?.1.parse().ok()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_plus_messages() {
      assert_eq!(parse("+<:cat:123>", 50), Some((1, Emoji::Custom { name: "cat".to_owned(), id: 123 })));
      assert_eq!(parse("+++<a:dance:9>", 50), Some((3, Emoji::Custom { name: "dance".to_owned(), id: 9 })));
      assert_eq!(parse("++:thumbsup:", 50), Some((2, Emoji::Named("thumbsup".to_owned()))));
      assert_eq!(parse(" ++👍 ", 50), Some((2, Emoji::Unicode("👍".to_owned()))));
      assert_eq!(parse("+1", 50), None);
      assert_eq!(parse("+ hello", 50), None);
      assert_eq!(parse("hello", 50), None);
      assert_eq!(parse("+", 50), None);
      assert_eq!(parse("+++:x:", 2), None);
      assert_eq!(parse("+<:bad:id>", 50), None);
   }

   #[test]
   fn names_reactions() {
      assert_eq!(reaction(&Emoji::Custom { name: "cat".to_owned(), id: 123 }).as_deref(), Some("cat%3A123"));
      assert_eq!(reaction(&Emoji::Unicode("👍".to_owned())).as_deref(), Some("%F0%9F%91%8D"));
      assert_eq!(reaction(&Emoji::Named("cat".to_owned())), None);
   }

   #[test]
   fn reads_cache_keys() {
      let (low, high) = bounds(42);
      assert_eq!(low, "00000000000000000042:");
      assert!(format!("{low}{:020}", 7) < high);
      assert_eq!(message_id("00000000000000000042:00000000000000000007"), Some(7));
      assert_eq!(message_id("junk"), None);
   }
}
