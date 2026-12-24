//! Plain pieces of Who Reacted: reaction keys, the too-many rule, and the
//! line drawn under a message.

/// Messages with more distinct reactions than this show nothing, as the
/// original plugin does.
pub const MOST_REACTIONS: usize = 10;
/// Fetches waiting or running at once stay under this many, so scrolling a
/// busy channel cannot queue minutes of reads nobody waits on.
pub const MOST_PENDING: usize = 50;

/// The key one emoji is fetched and stored under: its name, plus its id for a
/// server emoji.
#[must_use]
pub fn key(name: &str, id: Option<u64>) -> String {
   match id {
      Some(id) => format!("{name}:{id}"),
      None => name.to_owned(),
   }
}

/// The part of a key that is the emoji's name.
#[must_use]
pub fn key_name(key: &str) -> &str {
   match key.rsplit_once(':') {
      Some((name, id)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => name,
      _ => key,
   }
}

/// Encodes a whole reaction key for a request path: the emoji name encoded,
/// the `:id` tail for a server emoji left plain.
#[must_use]
pub fn encode_key(key: &str) -> String {
   let name = key_name(key);
   if name.len() == key.len() {
      encode(key)
   } else {
      format!("{}:{}", encode(name), &key[name.len() + 1..])
   }
}

/// Percent-encodes everything but unreserved bytes, so an emoji name can sit
/// in a request path.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::new();
   for byte in text.bytes() {
      let plain = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
      if plain {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// Joins one emoji's fetched names into the shown line: at most `max` names,
/// then a count of the rest. Empty when nobody is named yet.
#[must_use]
pub fn line(label: &str, names: &[String], max: usize) -> String {
   if names.is_empty() {
      return String::new();
   }
   let shown = names.iter().take(max.max(1));
   let mut text = format!("{label}: ");
   let mut count = 0usize;
   for name in shown {
      if count > 0 {
         text.push_str(", ");
      }
      text.push_str(name);
      count += 1;
   }
   let rest = names.len().saturating_sub(count);
   if rest > 0 {
      text.push_str(&format!(" and {rest} more"));
   }
   text
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keys_name_the_emoji() {
      assert_eq!(key("smile", None), "smile");
      assert_eq!(key("wave", Some(42)), "wave:42");
      assert_eq!(key_name("wave:42"), "wave");
      assert_eq!(key_name("smile"), "smile");
      // A unicode emoji's own name holds no colon-digit tail.
      assert_eq!(key_name("👍"), "👍");
   }

   #[test]
   fn encodes_for_paths() {
      assert_eq!(encode("wave"), "wave");
      assert_eq!(encode("👍"), "%F0%9F%91%8D");
      assert_eq!(encode("a b:c"), "a%20b%3Ac");
      assert_eq!(encode_key("wave:42"), "wave:42");
      assert_eq!(encode_key("a b:42"), "a%20b:42");
   }

   #[test]
   fn lines_cap_names() {
      let names = vec!["Ada".to_owned(), "Bo".to_owned(), "Cy".to_owned()];
      assert_eq!(line(":wave:", &names, 5), ":wave:: Ada, Bo, Cy");
      assert_eq!(line(":wave:", &names, 2), ":wave:: Ada, Bo and 1 more");
      assert_eq!(line(":wave:", &[], 5), "");
      assert_eq!(line(":wave:", &names, 0), ":wave:: Ada and 2 more");
   }
}
