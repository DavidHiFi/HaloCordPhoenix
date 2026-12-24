//! A server's feature list and the request body that pauses or resumes its invites, with no
//! Sunbird calls, so it tests on the host.

/// The feature Discord sets on a server whose invites are paused with no end.
pub const INVITES_DISABLED: &str = "INVITES_DISABLED";

/// What the plugin knows about one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guild {
   pub features: Vec<String>,
   pub owner:    Option<u64>,
}

impl Guild {
   /// Whether the server's invites are paused now.
   #[must_use]
   pub fn paused(&self) -> bool {
      self.features.iter().any(|feature| feature == INVITES_DISABLED)
   }

   /// Whether `me` owns the server. An unknown owner counts as not.
   #[must_use]
   pub fn owned_by(&self, me: Option<u64>) -> bool {
      me.is_some() && self.owner == me
   }
}

/// Which row the menu shows for a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
   Pause,
   Resume,
}

/// The row to show on `guild`'s menu, if any. `only_owned` hides both rows on servers `me`
/// does not own; `show_resume` offers the way back on a paused server.
#[must_use]
pub fn row(guild: &Guild, me: Option<u64>, only_owned: bool, show_resume: bool) -> Option<Row> {
   if only_owned && !guild.owned_by(me) {
      return None;
   }
   if guild.paused() {
      show_resume.then_some(Row::Resume)
   } else {
      Some(Row::Pause)
   }
}

/// `features` with the invite pause added (`pause`) or taken out, keeping the rest in order.
#[must_use]
pub fn with_pause(features: &[String], pause: bool) -> Vec<String> {
   let mut out = features
      .iter()
      .filter(|feature| *feature != INVITES_DISABLED)
      .cloned()
      .collect::<Vec<_>>();
   if pause {
      out.push(INVITES_DISABLED.to_owned());
   }
   out
}

/// The `PATCH /guilds/{id}` body that sets `features`.
#[must_use]
pub fn features_body(features: &[String]) -> String {
   let list = features.iter().map(|feature| quote(feature)).collect::<Vec<_>>().join(",");
   format!("{{\"features\":[{list}]}}")
}

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// Reads a snowflake that Discord writes as a string, or as a number in some caches.
#[must_use]
pub fn snowflake(text: &str) -> Option<u64> {
   text.trim().trim_matches('"').parse().ok()
}

/// The key the client's cache files a server under.
#[must_use]
pub fn cache_key(guild: u64) -> String {
   format!("{guild:020}")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn guild(features: &[&str], owner: Option<u64>) -> Guild {
      Guild {
         features: features.iter().map(|&feature| feature.to_owned()).collect(),
         owner,
      }
   }

   #[test]
   fn sees_a_pause() {
      assert!(guild(&["COMMUNITY", INVITES_DISABLED], None).paused());
      assert!(!guild(&["COMMUNITY"], None).paused());
      assert!(!guild(&[], None).paused());
   }

   #[test]
   fn picks_the_row() {
      let me = Some(7);
      let mine = guild(&["NEWS"], Some(7));
      let theirs = guild(&["NEWS"], Some(8));
      let paused = guild(&[INVITES_DISABLED], Some(7));
      assert_eq!(row(&mine, me, true, true), Some(Row::Pause));
      assert_eq!(row(&theirs, me, true, true), None);
      assert_eq!(row(&theirs, me, false, true), Some(Row::Pause));
      assert_eq!(row(&paused, me, true, true), Some(Row::Resume));
      assert_eq!(row(&paused, me, true, false), None);
      assert_eq!(row(&mine, None, true, true), None, "no user yet: hide");
      assert_eq!(row(&guild(&[], None), me, true, true), None, "unknown owner: hide");
   }

   #[test]
   fn adds_and_takes_the_pause_once() {
      let features = vec!["COMMUNITY".to_owned(), INVITES_DISABLED.to_owned(), "NEWS".to_owned()];
      assert_eq!(with_pause(&features, true), vec!["COMMUNITY", "NEWS", INVITES_DISABLED]);
      assert_eq!(with_pause(&features, false), vec!["COMMUNITY", "NEWS"]);
      assert_eq!(with_pause(&[], true), vec![INVITES_DISABLED]);
   }

   #[test]
   fn writes_the_body() {
      assert_eq!(features_body(&[]), r#"{"features":[]}"#);
      let features = vec!["A".to_owned(), INVITES_DISABLED.to_owned()];
      assert_eq!(features_body(&features), r#"{"features":["A","INVITES_DISABLED"]}"#);
   }

   #[test]
   fn escapes_json() {
      assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
      assert_eq!(quote("x\ny\u{1}"), "\"x\\ny\\u0001\"");
   }

   #[test]
   fn reads_ids_and_keys() {
      assert_eq!(snowflake("\"123\""), Some(123));
      assert_eq!(snowflake(" 45 "), Some(45));
      assert_eq!(snowflake("nope"), None);
      assert_eq!(cache_key(42), "00000000000000000042");
   }
}
