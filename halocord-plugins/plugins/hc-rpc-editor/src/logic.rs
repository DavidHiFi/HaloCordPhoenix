//! RPCEditor's field filling, as in TestCord's plugin: your replacement text may carry
//! the original activity's own fields as `:name:` and friends, and the word `null` on
//! its own hides the field.

/// One activity as it stands, the values replacements are filled from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
   pub name: String,
   pub details: String,
   pub state: String,
   pub large_image: String,
   pub large_text: String,
   pub small_image: String,
   pub small_text: String,
}

/// Fills the `:tokens:` in one replacement field from the snapshot, like the
/// original. A field holding exactly `null` reads as empty.
#[must_use]
pub fn fill(template: &str, snapshot: &Snapshot) -> String {
   if template == "null" {
      return String::new();
   }
   template
      .replace(":name:", &snapshot.name)
      .replace(":details:", &snapshot.details)
      .replace(":state:", &snapshot.state)
      .replace(":large_image:", &snapshot.large_image)
      .replace(":large_text:", &snapshot.large_text)
      .replace(":small_image:", &snapshot.small_image)
      .replace(":small_text:", &snapshot.small_text)
}

/// Whether an app id is shaped like Discord's: 17 to 20 digits. (The original also
/// checks the timestamp inside the id; the digit shape is what the editor gates on.)
#[must_use]
pub fn valid_app_id(text: &str) -> bool {
   (17..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether a stream address is a Twitch or YouTube channel page, as the original checks.
#[must_use]
pub fn valid_stream_url(text: &str) -> bool {
   for host in ["twitch.tv/", "youtube.com/"] {
      if let Some(at) = text.find(host) {
         let before = &text[..at];
         let scheme_ok = before == "http://" || before == "https://" || before == "http://www." || before == "https://www.";
         let after = &text[at + host.len()..];
         if scheme_ok && after.chars().next().is_some_and(|letter| letter.is_ascii_alphanumeric() || letter == '_') {
            return true;
         }
      }
   }
   false
}

/// A JSON string literal for `text`, quotes and all.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The activity type choices the original offers, label first.
pub const TYPE_OPTIONS: &[(&str, u32)] = &[
   ("Playing", 0),
   ("Watching", 3),
   ("Listening", 2),
   ("Competing", 5),
   ("Streaming", 1),
];

#[cfg(test)]
mod tests {
   use super::*;

   fn sample() -> Snapshot {
      Snapshot {
         name: "Cool Game".to_owned(),
         details: "Level 3".to_owned(),
         state: "In a forest".to_owned(),
         large_image: "big".to_owned(),
         large_text: "Big".to_owned(),
         small_image: "small".to_owned(),
         small_text: "Small".to_owned(),
      }
   }

   #[test]
   fn filling_tokens() {
      let snap = sample();
      assert_eq!(fill("Now: :name:!", &snap), "Now: Cool Game!");
      assert_eq!(fill(":details: / :state:", &snap), "Level 3 / In a forest");
      assert_eq!(fill(":large_image::small_text:", &snap), "bigSmall");
      assert_eq!(fill("plain", &snap), "plain");
      assert_eq!(fill("null", &snap), "");
      assert_eq!(fill("null and void", &snap), "null and void");
   }

   #[test]
   fn shapes() {
      assert!(valid_app_id("1108588077900898414"));
      assert!(valid_app_id("12345678901234567"));
      assert!(!valid_app_id("123"));
      assert!(!valid_app_id("abcdefghijklmnopq"));
      assert!(!valid_app_id("123456789012345678901"));
      assert!(valid_stream_url("https://www.twitch.tv/someone"));
      assert!(valid_stream_url("http://youtube.com/watch?v=x"));
      assert!(!valid_stream_url("https://example.com/someone"));
      assert!(!valid_stream_url("twitch.tv/someone"));
      assert_eq!(json_string("a \"b\"\n"), "\"a \\\"b\\\"\\n\"");
      assert_eq!(TYPE_OPTIONS[4], ("Streaming", 1));
   }
}
