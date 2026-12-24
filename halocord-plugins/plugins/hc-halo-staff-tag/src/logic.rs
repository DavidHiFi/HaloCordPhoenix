//! Who counts as a server's staff, from its roles, with no Sunbird calls, so it tests on the host.

use std::collections::HashMap;

const ADMINISTRATOR: u64 = 1 << 3;
/// Manage Server, Channels, Roles, Messages, Threads or Events, Kick, Ban, Mute, Deafen or Move
/// Members: the permissions HaloCord's StaffTag counted as managing.
const MANAGING: u64 = (1 << 1)
   | (1 << 2)
   | (1 << 4)
   | (1 << 5)
   | (1 << 13)
   | (1 << 22)
   | (1 << 23)
   | (1 << 24)
   | (1 << 28)
   | (1 << 33)
   | (1 << 34);

/// One of a server's roles, as its staff mark needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Role {
   pub permissions: u64,
   /// 0xRRGGBB, or 0 for none.
   pub color:       u32,
   pub position:    i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Owner,
   Admin,
   Management,
}

impl Kind {
   /// The kind's own colour (ARGB): gold, silver, bronze.
   #[must_use]
   pub const fn color(self) -> u32 {
      match self {
         Self::Owner => 0xFFF0_B232,
         Self::Admin => 0xFFC9_CDD2,
         Self::Management => 0xFFCD_7F32,
      }
   }
}

/// What `user` is on server `guild` (owned by `owner`) with `member_roles`, or none.
#[must_use]
pub fn kind(user: u64, guild: u64, owner: Option<u64>, member_roles: &[u64], roles: &HashMap<u64, Role>) -> Option<Kind> {
   if owner == Some(user) {
      return Some(Kind::Owner);
   }
   let everyone = roles.get(&guild).map_or(0, |role| role.permissions);
   let permissions = member_roles.iter().filter_map(|id| roles.get(id)).fold(everyone, |all, role| all | role.permissions);
   if permissions & ADMINISTRATOR != 0 {
      Some(Kind::Admin)
   } else if permissions & MANAGING != 0 {
      Some(Kind::Management)
   } else {
      None
   }
}

/// The colour of the highest of `member_roles` that has one, as ARGB.
#[must_use]
pub fn role_color(member_roles: &[u64], roles: &HashMap<u64, Role>) -> Option<u32> {
   member_roles
      .iter()
      .filter_map(|id| roles.get(id))
      .filter(|role| role.color != 0)
      .max_by_key(|role| role.position)
      .map(|role| 0xFF00_0000 | role.color)
}

/// The key Phoenix's cache files a server under: its id padded to 20 digits.
#[must_use]
pub fn guild_key(guild: u64) -> String {
   format!("{guild:020}")
}

/// The `LIKE` pattern for every member row of `guild` (`<guild:020>:<user:020>`).
#[must_use]
pub fn members_pattern(guild: u64) -> String {
   format!("{}:%", guild_key(guild))
}

/// The `LIKE` pattern for `channel`'s row, whichever server holds it (`<guild:020>:<channel:020>`).
#[must_use]
pub fn channel_pattern(channel: u64) -> String {
   format!("%:{channel:020}")
}

/// The server in a channel row's key, `None` for a DM's (server 0).
#[must_use]
pub fn guild_in_key(key: &str) -> Option<u64> {
   key.split_once(':')?.0.parse().ok().filter(|guild| *guild != 0)
}

/// The server a request's `guild_id` query names, as profile popouts opened in a server ask.
#[must_use]
pub fn query_guild(query: &[(String, String)]) -> Option<u64> {
   query.iter().find(|(key, _)| key == "guild_id").and_then(|(_, value)| value.parse().ok()).filter(|guild| *guild != 0)
}

/// A badge icon Desktop Sunbird fetches from `url` (https only): `phx_u_` and the URL's bytes in hex.
#[must_use]
pub fn badge_icon(url: &str) -> String {
   let mut icon = String::from("phx_u_");
   for byte in url.bytes() {
      icon.push_str(&format!("{byte:02x}"));
   }
   icon
}

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         letter if u32::from(letter) < 0x20 => {},
         _ => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// One profile badge's JSON: its id, its tooltip and its icon.
#[must_use]
pub fn badge(id: &str, description: &str, icon: &str) -> String {
   format!("{{\"id\":{},\"description\":{},\"icon\":{}}}", quoted(id), quoted(description), quoted(icon))
}

/// `body` (a profile) with `entry` first in its top-level `badges` list, which it makes when the
/// body has none. `listed` is whether the parsed body has a top-level `badges` key: when it does
/// but the text has none spelled plainly (an escaped key), nothing is added rather than a second
/// key. None when the body is not a JSON object or its `badges` is not a list. Text-level like
/// David's Client Side Badges, so the rest of the profile goes back byte for byte; the caller
/// checks the parsed list for a badge of its own already there.
#[must_use]
pub fn add_badge(body: &str, entry: &str, listed: bool) -> Option<String> {
   let trimmed = body.trim_start();
   if !trimmed.starts_with('{') {
      return None;
   }
   if let Some(at) = top_level_key(body, "badges") {
      let rest = &body[at + "\"badges\"".len()..];
      let colon = rest.find(':')?;
      let after = &rest[colon + 1..];
      let open = after.len() - after.trim_start().len();
      if !after[open..].starts_with('[') {
         return None;
      }
      let split = at + "\"badges\"".len() + colon + 1 + open + 1;
      let joiner = if body[split..].trim_start().starts_with(']') { "" } else { "," };
      return Some(format!("{}{entry}{joiner}{}", &body[..split], &body[split..]));
   }
   if listed {
      return None;
   }
   let split = body.len() - trimmed.len() + 1;
   let joiner = if body[split..].trim_start().starts_with('}') { "" } else { "," };
   Some(format!("{}\"badges\":[{entry}]{joiner}{}", &body[..split], &body[split..]))
}

/// Where `"key"` starts as a key of the outermost object (not inside a nested one or a string).
fn top_level_key(body: &str, key: &str) -> Option<usize> {
   let wanted = format!("\"{key}\"");
   let bytes = body.as_bytes();
   let mut depth = 0_i32;
   let mut at = 0;
   while at < bytes.len() {
      match bytes[at] {
         b'"' => {
            if depth == 1 && body[at..].starts_with(&wanted) && body[at + wanted.len()..].trim_start().starts_with(':') {
               return Some(at);
            }
            at += 1;
            while at < bytes.len() && bytes[at] != b'"' {
               at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
         },
         b'{' | b'[' => depth += 1,
         b'}' | b']' => depth -= 1,
         _ => {},
      }
      at += 1;
   }
   None
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_the_profile_server() {
      let query = vec![("with_mutual_guilds".to_owned(), "true".to_owned()), ("guild_id".to_owned(), "123".to_owned())];
      assert_eq!(query_guild(&query), Some(123));
      assert_eq!(query_guild(&[("guild_id".to_owned(), "0".to_owned())]), None);
      assert_eq!(query_guild(&[]), None);
   }

   #[test]
   fn wraps_the_icon_url() {
      assert_eq!(badge_icon("https://a"), "phx_u_68747470733a2f2f61");
   }

   #[test]
   fn adds_a_badge() {
      let entry = badge("staff", "Admin", "phx_u_00");
      assert_eq!(entry, r#"{"id":"staff","description":"Admin","icon":"phx_u_00"}"#);
      assert_eq!(
         add_badge(r#"{"user":{"id":"1"},"badges":[]}"#, &entry, true).as_deref(),
         Some(r#"{"user":{"id":"1"},"badges":[{"id":"staff","description":"Admin","icon":"phx_u_00"}]}"#)
      );
      assert_eq!(
         add_badge(r#"{"badges":[{"id":"a"}]}"#, &entry, true).as_deref(),
         Some(r#"{"badges":[{"id":"staff","description":"Admin","icon":"phx_u_00"},{"id":"a"}]}"#)
      );
      assert_eq!(
         add_badge(r#"{"user":{"id":"1"}}"#, &entry, false).as_deref(),
         Some(r#"{"badges":[{"id":"staff","description":"Admin","icon":"phx_u_00"}],"user":{"id":"1"}}"#)
      );
      // A nested list named badges (the guild member's) is not the profile's.
      assert_eq!(
         add_badge(r#"{"guild_badges":[],"guild_member":{"badges":[]},"badges":[]}"#, &entry, true).as_deref(),
         Some(r#"{"guild_badges":[],"guild_member":{"badges":[]},"badges":[{"id":"staff","description":"Admin","icon":"phx_u_00"}]}"#)
      );
      // An escaped key the parser saw: no second `badges`.
      assert_eq!(add_badge(r#"{"\u0062adges":[]}"#, &entry, true), None);
      assert_eq!(add_badge("[]", &entry, false), None);
      assert_eq!(quoted("a\"b\\c"), r#""a\"b\\c""#);
   }

   #[test]
   fn the_server_comes_from_the_channel_key() {
      // Sunbird's desktop place names the channel but never the server.
      assert_eq!(channel_pattern(42), "%:00000000000000000042");
      assert_eq!(guild_in_key("00112233445566778899:00000000000000000042"), Some(112_233_445_566_778_899));
      assert_eq!(guild_in_key("00000000000000000000:00000000000000000042"), None);
      assert_eq!(guild_in_key("junk"), None);
   }

   #[test]
   fn cache_keys_are_padded() {
      // Phoenix pads ids to 20 digits; the unpadded id matched no row at all.
      assert_eq!(guild_key(112_233_445_566_778_899), "00112233445566778899");
      assert_eq!(members_pattern(5), "00000000000000000005:%");
      assert_ne!(guild_key(112_233_445_566_778_899), 112_233_445_566_778_899_u64.to_string());
   }

   fn roles() -> HashMap<u64, Role> {
      HashMap::from([
         (1, Role { permissions: 1 << 10, color: 0, position: 0 }),
         (10, Role { permissions: ADMINISTRATOR, color: 0xFF0000, position: 5 }),
         (11, Role { permissions: 1 << 13, color: 0x00FF00, position: 3 }),
         (12, Role { permissions: 1 << 11, color: 0x0000FF, position: 1 }),
         (13, Role { permissions: 1 << 40, color: 0, position: 2 }),
      ])
   }

   #[test]
   fn sorts_staff() {
      let roles = roles();
      assert_eq!(kind(7, 1, Some(7), &[], &roles), Some(Kind::Owner));
      assert_eq!(kind(8, 1, Some(7), &[12, 10], &roles), Some(Kind::Admin));
      assert_eq!(kind(8, 1, Some(7), &[11], &roles), Some(Kind::Management));
      assert_eq!(kind(8, 1, Some(7), &[12], &roles), None);
      assert_eq!(kind(8, 1, None, &[13, 99], &roles), None);
      let mut generous = roles.clone();
      generous.insert(1, Role { permissions: 1 << 5, color: 0, position: 0 });
      assert_eq!(kind(8, 1, None, &[], &generous), Some(Kind::Management));
   }

   #[test]
   fn picks_the_top_colour() {
      let roles = roles();
      assert_eq!(role_color(&[12, 11], &roles), Some(0xFF00_FF00));
      assert_eq!(role_color(&[13], &roles), None);
      assert_eq!(role_color(&[], &roles), None);
   }
}
