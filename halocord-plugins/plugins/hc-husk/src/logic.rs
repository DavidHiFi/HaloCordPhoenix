//! Which emoji Husk reacts with and the request path for it, with no Sunbird calls.

/// The emoji a reaction uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Emoji {
   /// A server emoji, sent as `name:id`.
   Custom { name: String, id: u64 },
   /// A plain emoji character such as 💀.
   Unicode(String),
}

/// Reads the emoji from settings: a custom one when the name is a word and an id is set (or one
/// was found in this server), else the name itself as a plain emoji.
pub fn choose(name: &str, id_setting: &str, found: Option<u64>) -> Option<Emoji> {
   let name = name.trim().trim_matches(':');
   if name.is_empty() {
      return None;
   }
   let word = name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
   if !word {
      return Some(Emoji::Unicode(name.to_owned()));
   }
   let id = found.or_else(|| id_setting.trim().parse::<u64>().ok().filter(|id| *id > 0))?;
   Some(Emoji::Custom { name: name.to_owned(), id })
}

/// Percent-encodes everything but letters, digits and `-_.~`, as a URL path needs.
fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// `PUT` this to add your reaction.
pub fn reaction_path(channel: u64, message: u64, emoji: &Emoji) -> String {
   let emoji = match emoji {
      Emoji::Custom { name, id } => format!("{}:{id}", encode(name)),
      Emoji::Unicode(text) => encode(text),
   };
   format!("/channels/{channel}/messages/{message}/reactions/{emoji}/@me")
}

/// A snowflake as the cache keys it: zero-padded to 20 digits.
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn custom_from_setting_or_server() {
      assert_eq!(choose("husk", "42", None), Some(Emoji::Custom { name: "husk".into(), id: 42 }));
      assert_eq!(choose(":husk:", "42", Some(7)), Some(Emoji::Custom { name: "husk".into(), id: 7 }));
      assert_eq!(choose("husk", "", None), None);
      assert_eq!(choose("husk", "nope", None), None);
      assert_eq!(choose("  ", "42", None), None);
   }

   #[test]
   fn unicode_names() {
      assert_eq!(choose("💀", "42", None), Some(Emoji::Unicode("💀".into())));
   }

   #[test]
   fn paths() {
      let custom = Emoji::Custom { name: "husk".into(), id: 42 };
      assert_eq!(reaction_path(1, 2, &custom), "/channels/1/messages/2/reactions/husk:42/@me");
      let skull = Emoji::Unicode("💀".into());
      assert_eq!(reaction_path(1, 2, &skull), "/channels/1/messages/2/reactions/%F0%9F%92%80/@me");
      assert_eq!(key(5), "00000000000000000005");
   }
}
