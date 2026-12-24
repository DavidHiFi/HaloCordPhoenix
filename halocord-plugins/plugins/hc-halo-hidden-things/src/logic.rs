//! Who may see a channel, from a server's roles and the channel's overwrites, with no Sunbird
//! calls, so it tests on the host. This is Discord's own order: the server's base permissions
//! from @everyone and the member's roles, Administrator and the owner see everything, then the
//! channel's @everyone overwrite, its role overwrites together, and the member's own overwrite.

use std::collections::HashMap;

pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const ADMINISTRATOR: u64 = 1 << 3;
/// A channel the server lists only in its Server Guide (`IS_GUILD_RESOURCE_CHANNEL`).
pub const RESOURCE_FLAG: u64 = 1 << 7;
/// Guild feature a server has while its invites are paused.
pub const INVITES_DISABLED: &str = "INVITES_DISABLED";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
   pub id:     u64,
   /// 0 for a role, 1 for a member.
   pub kind:   u8,
   pub allow:  u64,
   pub deny:   u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Role {
   pub name:        String,
   pub permissions: u64,
   pub position:    i64,
}

/// What `me` may do in a channel with `overwrites`, on server `guild` owned by `owner`.
#[must_use]
pub fn permissions(
   me: u64,
   guild: u64,
   owner: Option<u64>,
   my_roles: &[u64],
   roles: &HashMap<u64, Role>,
   overwrites: &[Overwrite],
) -> u64 {
   if owner == Some(me) {
      return u64::MAX;
   }
   let everyone = roles.get(&guild).map_or(0, |role| role.permissions);
   let mut allowed =
      my_roles.iter().filter_map(|id| roles.get(id)).fold(everyone, |all, role| all | role.permissions);
   if allowed & ADMINISTRATOR != 0 {
      return u64::MAX;
   }
   if let Some(base) = overwrites.iter().find(|over| over.kind == 0 && over.id == guild) {
      allowed = (allowed & !base.deny) | base.allow;
   }
   let (allow, deny) = overwrites
      .iter()
      .filter(|over| over.kind == 0 && over.id != guild && my_roles.contains(&over.id))
      .fold((0, 0), |(allow, deny), over| (allow | over.allow, deny | over.deny));
   allowed = (allowed & !deny) | allow;
   if let Some(own) = overwrites.iter().find(|over| over.kind == 1 && over.id == me) {
      allowed = (allowed & !own.deny) | own.allow;
   }
   allowed
}

/// Whether `me` sees the channel in the channel list.
#[must_use]
pub fn can_view(
   me: u64,
   guild: u64,
   owner: Option<u64>,
   my_roles: &[u64],
   roles: &HashMap<u64, Role>,
   overwrites: &[Overwrite],
) -> bool {
   permissions(me, guild, owner, my_roles, roles, overwrites) & VIEW_CHANNEL != 0
}

/// Who sees a channel: the names of the roles that do (highest first, "@everyone" when nothing
/// hides it), and how many people its overwrites let in by name.
#[must_use]
pub fn seen_by(guild: u64, roles: &HashMap<u64, Role>, overwrites: &[Overwrite]) -> (Vec<String>, usize) {
   let everyone_role = roles.get(&guild).map_or(0, |role| role.permissions);
   let everyone_over = overwrites.iter().find(|over| over.kind == 0 && over.id == guild);
   let everyone_sees = match everyone_over {
      Some(over) if over.allow & VIEW_CHANNEL != 0 => true,
      Some(over) if over.deny & VIEW_CHANNEL != 0 => false,
      _ => everyone_role & VIEW_CHANNEL != 0,
   };
   let people = overwrites.iter().filter(|over| over.kind == 1 && over.allow & VIEW_CHANNEL != 0).count();
   if everyone_sees {
      return (vec!["@everyone".to_owned()], people);
   }
   let mut found: Vec<&Role> = roles
      .iter()
      .filter(|(id, _)| **id != guild)
      .filter(|(id, role)| {
         if role.permissions & ADMINISTRATOR != 0 {
            return true;
         }
         match overwrites.iter().find(|over| over.kind == 0 && over.id == **id) {
            Some(over) if over.allow & VIEW_CHANNEL != 0 => true,
            Some(over) if over.deny & VIEW_CHANNEL != 0 => false,
            _ => everyone_over.is_none() && role.permissions & VIEW_CHANNEL != 0,
         }
      })
      .map(|(_, role)| role)
      .collect();
   found.sort_by(|a, b| b.position.cmp(&a.position).then_with(|| a.name.cmp(&b.name)));
   (found.into_iter().map(|role| role.name.clone()).collect(), people)
}

/// A channel type's plain name, or none for types the list never shows (threads, DMs).
#[must_use]
pub const fn kind_name(kind: i64) -> Option<&'static str> {
   match kind {
      0 => Some("Text"),
      2 => Some("Voice"),
      4 => Some("Category"),
      5 => Some("Announcements"),
      13 => Some("Stage"),
      14 => Some("Directory"),
      15 => Some("Forum"),
      16 => Some("Media"),
      _ => None,
   }
}

/// Milliseconds since the Unix epoch of a Discord timestamp like `2026-12-09T07:14:21.513+00:00`
/// (UTC, as Discord sends them; the offset is read too).
#[must_use]
pub fn iso_ms(text: &str) -> Option<u64> {
   let bytes = text.as_bytes();
   let number = |from: usize, len: usize| -> Option<i64> { text.get(from..from + len)?.parse().ok() };
   if bytes.len() < 19 || bytes.get(4) != Some(&b'-') || bytes.get(10) != Some(&b'T') {
      return None;
   }
   let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
   let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
   let mut rest = &text[19..];
   let mut millis = 0_i64;
   if let Some(fraction) = rest.strip_prefix('.') {
      let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
      rest = &fraction[digits.len()..];
      millis = format!("{digits:0<3}").get(..3)?.parse().ok()?;
   }
   let offset = match rest.as_bytes().first() {
      Some(sign @ (b'+' | b'-')) => {
         let hours: i64 = rest.get(1..3)?.parse().ok()?;
         let minutes: i64 = rest.get(4..6)?.parse().ok()?;
         let total = hours * 60 + minutes;
         if *sign == b'+' { total } else { -total }
      },
      _ => 0,
   };
   // Days from 1970-01-01 to the date, by Howard Hinnant's days_from_civil.
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let year_of_era = year - era * 400;
   let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
   let days = era * 146_097 + day_of_era - 719_468;
   let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset * 60;
   u64::try_from(seconds * 1_000 + millis).ok()
}

/// The cache's key for an id: 20 digits, zero-padded.
#[must_use]
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

/// `names` joined for one line, the rest counted once there are more than `most`.
#[must_use]
pub fn short_list(names: &[String], most: usize) -> String {
   if names.len() <= most {
      return names.join(", ");
   }
   format!("{} and {} more", names[..most].join(", "), names.len() - most)
}

/// A web link to a channel.
#[must_use]
pub fn channel_link(guild: u64, channel: u64) -> String {
   format!("https://discord.com/channels/{guild}/{channel}")
}

/// The `LIKE` pattern for `channel`'s cache row, whichever server holds it (`<guild:020>:<channel:020>`).
#[must_use]
pub fn channel_pattern(channel: u64) -> String {
   format!("%:{channel:020}")
}

/// The server in a channel row's cache key, `None` for a DM's (server 0). Sunbird's desktop place
/// never names the server, so it is read from here.
#[must_use]
pub fn guild_in_key(key: &str) -> Option<u64> {
   key.split_once(':')?.0.parse().ok().filter(|guild| *guild != 0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_server_comes_from_the_channel_key() {
      assert_eq!(channel_pattern(42), "%:00000000000000000042");
      assert_eq!(guild_in_key("00112233445566778899:00000000000000000042"), Some(112_233_445_566_778_899));
      assert_eq!(guild_in_key("00000000000000000000:00000000000000000042"), None);
      assert_eq!(guild_in_key("junk"), None);
   }

   const GUILD: u64 = 100;
   const ME: u64 = 7;
   const MODS: u64 = 200;
   const MEMBERS: u64 = 300;

   fn roles() -> HashMap<u64, Role> {
      let mut roles = HashMap::new();
      roles.insert(GUILD, Role { name: "@everyone".into(), permissions: VIEW_CHANNEL | (1 << 11), position: 0 });
      roles.insert(MODS, Role { name: "Mods".into(), permissions: 1 << 13, position: 5 });
      roles.insert(MEMBERS, Role { name: "Members".into(), permissions: 0, position: 1 });
      roles.insert(400, Role { name: "Admin".into(), permissions: ADMINISTRATOR, position: 9 });
      roles
   }

   fn hide_from_everyone() -> Overwrite {
      Overwrite { id: GUILD, kind: 0, allow: 0, deny: VIEW_CHANNEL }
   }

   #[test]
   fn open_channel_is_seen() {
      assert!(can_view(ME, GUILD, None, &[MEMBERS], &roles(), &[]));
   }

   #[test]
   fn everyone_deny_hides_it() {
      assert!(!can_view(ME, GUILD, None, &[MEMBERS], &roles(), &[hide_from_everyone()]));
   }

   #[test]
   fn role_allow_beats_everyone_deny() {
      let overs = [hide_from_everyone(), Overwrite { id: MODS, kind: 0, allow: VIEW_CHANNEL, deny: 0 }];
      assert!(can_view(ME, GUILD, None, &[MODS], &roles(), &overs));
      assert!(!can_view(ME, GUILD, None, &[MEMBERS], &roles(), &overs));
   }

   #[test]
   fn role_allow_beats_another_roles_deny() {
      let overs = [
         Overwrite { id: MEMBERS, kind: 0, allow: 0, deny: VIEW_CHANNEL },
         Overwrite { id: MODS, kind: 0, allow: VIEW_CHANNEL, deny: 0 },
      ];
      assert!(can_view(ME, GUILD, None, &[MEMBERS, MODS], &roles(), &overs));
   }

   #[test]
   fn member_deny_beats_role_allow() {
      let overs = [
         Overwrite { id: MODS, kind: 0, allow: VIEW_CHANNEL, deny: 0 },
         Overwrite { id: ME, kind: 1, allow: 0, deny: VIEW_CHANNEL },
      ];
      assert!(!can_view(ME, GUILD, None, &[MODS], &roles(), &overs));
   }

   #[test]
   fn member_allow_opens_it() {
      let overs = [hide_from_everyone(), Overwrite { id: ME, kind: 1, allow: VIEW_CHANNEL, deny: 0 }];
      assert!(can_view(ME, GUILD, None, &[], &roles(), &overs));
   }

   #[test]
   fn owner_and_admin_see_everything() {
      assert!(can_view(ME, GUILD, Some(ME), &[], &roles(), &[hide_from_everyone()]));
      assert!(can_view(ME, GUILD, None, &[400], &roles(), &[hide_from_everyone()]));
   }

   #[test]
   fn seen_by_lists_allowed_roles_and_admins() {
      let overs = [
         hide_from_everyone(),
         Overwrite { id: MODS, kind: 0, allow: VIEW_CHANNEL, deny: 0 },
         Overwrite { id: 9, kind: 1, allow: VIEW_CHANNEL, deny: 0 },
         Overwrite { id: 10, kind: 1, allow: 0, deny: VIEW_CHANNEL },
      ];
      let (names, people) = seen_by(GUILD, &roles(), &overs);
      assert_eq!(names, vec!["Admin".to_owned(), "Mods".to_owned()]);
      assert_eq!(people, 1);
   }

   #[test]
   fn seen_by_everyone_when_nothing_hides_it() {
      let (names, _) = seen_by(GUILD, &roles(), &[]);
      assert_eq!(names.first().map(String::as_str), Some("@everyone"));
   }

   #[test]
   fn kinds_and_keys() {
      assert_eq!(kind_name(2), Some("Voice"));
      assert_eq!(kind_name(11), None);
      assert_eq!(key(100_000_000_000_000_123), "00100000000000000123");
      assert_eq!(channel_link(1, 2), "https://discord.com/channels/1/2");
   }

   #[test]
   fn iso_times() {
      assert_eq!(iso_ms("1970-01-01T00:00:00+00:00"), Some(0));
      assert_eq!(iso_ms("2026-12-09T07:14:21.513111+00:00"), Some(1_796_800_461_513));
      assert_eq!(iso_ms("2026-12-09T08:14:21.513+01:00"), Some(1_796_800_461_513));
      assert_eq!(iso_ms("2000-02-29T12:00:00Z"), Some(951_825_600_000));
      assert_eq!(iso_ms("nope"), None);
   }

   #[test]
   fn short_list_counts_the_rest() {
      let names: Vec<String> = ["a", "b", "c"].iter().map(|name| (*name).to_owned()).collect();
      assert_eq!(short_list(&names, 5), "a, b, c");
      assert_eq!(short_list(&names, 2), "a, b and 1 more");
   }
}
