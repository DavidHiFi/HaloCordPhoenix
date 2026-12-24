//! What Duplicate Category decides, kept apart from the host so it can be tested.

use std::collections::HashSet;

/// Discord's channel type for a category.
pub const CATEGORY: i64 = 4;
/// Categories remembered for the menu row; past this the oldest list is dropped and rebuilt.
pub const MOST_CATEGORIES: usize = 5000;
/// Discord's longest channel name.
pub const LONGEST_NAME: usize = 100;

/// The categories seen on the gateway, so the menu row shows only on them.
#[derive(Default)]
pub struct Categories {
   ids:  HashSet<u64>,
   /// False until the first READY, when nothing is known and the row shows everywhere.
   seen: bool,
}

impl Categories {
   pub fn ready(&mut self) {
      self.ids.clear();
      self.seen = true;
   }

   pub fn note(&mut self, channel: u64, kind: i64) {
      if kind != CATEGORY {
         self.ids.remove(&channel);
         return;
      }
      if self.ids.len() >= MOST_CATEGORIES {
         self.ids.clear();
      }
      self.ids.insert(channel);
   }

   pub fn forget(&mut self, channel: u64) {
      self.ids.remove(&channel);
   }

   pub fn shows_row(&self, channel: u64) -> bool {
      !self.seen || self.ids.contains(&channel)
   }

   #[cfg_attr(not(test), allow(dead_code))]
   pub fn len(&self) -> usize {
      self.ids.len()
   }
}

/// One permission overwrite as Discord sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overwrite {
   pub id:    u64,
   pub kind:  i64,
   pub allow: String,
   pub deny:  String,
}

/// The name as it will be sent: trimmed and cut to Discord's limit, or nothing when blank.
pub fn clean_name(typed: &str) -> Option<String> {
   let name: String = typed.trim().chars().take(LONGEST_NAME).collect();
   (!name.is_empty()).then_some(name)
}

fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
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

/// Bitfields are sent as digit strings; anything else becomes "0".
fn bits(text: &str) -> &str {
   if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) { text } else { "0" }
}

/// The create-channel body, the same fields the original sends.
pub fn body(name: &str, overwrites: &[Overwrite], copy: bool) -> String {
   let list = if copy {
      overwrites
         .iter()
         .map(|o| {
            format!(
               r#"{{"id":"{}","type":{},"allow":"{}","deny":"{}"}}"#,
               o.id,
               o.kind,
               bits(&o.allow),
               bits(&o.deny)
            )
         })
         .collect::<Vec<_>>()
         .join(",")
   } else {
      String::new()
   };
   format!(r#"{{"name":{},"type":{CATEGORY},"permission_overwrites":[{list}]}}"#, quote(name))
}

pub fn route(guild: u64) -> String {
   format!("/guilds/{guild}/channels")
}

/// Why Discord said no, in words.
pub fn refusal(status: u16) -> String {
   match status {
      400 => "Discord did not accept that name or one of the permissions".to_owned(),
      403 => "you need the Manage Channels permission".to_owned(),
      404 => "the original category no longer exists".to_owned(),
      429 => "Discord asked to slow down, try again in a moment".to_owned(),
      other => format!("Discord answered {other}"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_the_same_body_as_the_original() {
      let o = vec![
         Overwrite { id: 111, kind: 0, allow: "1024".into(), deny: "0".into() },
         Overwrite { id: 222, kind: 1, allow: "x".into(), deny: "2048".into() },
      ];
      assert_eq!(
         body("Games \"2\"", &o, true),
         r#"{"name":"Games \"2\"","type":4,"permission_overwrites":[{"id":"111","type":0,"allow":"1024","deny":"0"},{"id":"222","type":1,"allow":"0","deny":"2048"}]}"#
      );
      assert_eq!(body("a", &o, false), r#"{"name":"a","type":4,"permission_overwrites":[]}"#);
      assert_eq!(route(9), "/guilds/9/channels");
      assert!(refusal(403).contains("Manage Channels"));
   }

   #[test]
   fn cleans_names() {
      assert_eq!(clean_name("  Voice  "), Some("Voice".into()));
      assert_eq!(clean_name("   "), None);
      assert_eq!(clean_name(&"x".repeat(150)).map(|n| n.len()), Some(100));
   }

   #[test]
   fn shows_the_row_only_on_categories_and_caps() {
      let mut c = Categories::default();
      assert!(c.shows_row(5));
      c.ready();
      assert!(!c.shows_row(5));
      c.note(5, CATEGORY);
      c.note(6, 0);
      assert!(c.shows_row(5) && !c.shows_row(6));
      c.note(5, 0);
      assert!(!c.shows_row(5));
      for id in 0..(MOST_CATEGORIES as u64 + 3) {
         c.note(id + 100, CATEGORY);
      }
      assert!(c.len() <= MOST_CATEGORIES);
      c.forget(MOST_CATEGORIES as u64 + 102);
      assert!(!c.shows_row(MOST_CATEGORIES as u64 + 102));
   }
}
