//! Which tag a member gets, from a server's roles, with no Sunbird calls, so it tests on the host.

use std::collections::HashMap;

const ADMINISTRATOR: u64 = 1 << 3;
/// Manage Server, Manage Channels, Manage Roles.
const STAFF: u64 = (1 << 5) | (1 << 4) | (1 << 28);
/// Manage Messages, Kick Members, Ban Members.
const MOD: u64 = (1 << 13) | (1 << 1) | (1 << 2);
/// Move, Mute and Deafen Members.
const VC_MOD: u64 = (1 << 24) | (1 << 22) | (1 << 23);
/// Moderate Members (timeouts).
const CHAT_MOD: u64 = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
   Webhook,
   Owner,
   Admin,
   Staff,
   Mod,
   VcMod,
   ChatMod,
}

impl Tag {
   /// The tags a member can hold, in the order they are tried.
   pub const MEMBER: [Self; 6] = [Self::Owner, Self::Admin, Self::Staff, Self::Mod, Self::VcMod, Self::ChatMod];

   #[must_use]
   pub const fn label(self) -> &'static str {
      match self {
         Self::Webhook => "Webhook",
         Self::Owner => "Owner",
         Self::Admin => "Admin",
         Self::Staff => "Staff",
         Self::Mod => "Mod",
         Self::VcMod => "VC Mod",
         Self::ChatMod => "Chat Mod",
      }
   }

   /// The tag's colour (ARGB), as Vencord's MoreUserTags draws them.
   #[must_use]
   pub const fn color(self) -> u32 {
      match self {
         Self::Webhook => 0xFF99_AAB5,
         Self::Owner => 0xFFF0_B232,
         Self::Admin => 0xFFED_4245,
         Self::Staff => 0xFF57_F287,
         Self::Mod => 0xFF58_65F2,
         Self::VcMod => 0xFF00_A8FC,
         Self::ChatMod => 0xFFEB_459E,
      }
   }

   const fn fits(self, permissions: u64) -> bool {
      match self {
         Self::Webhook | Self::Owner => false,
         Self::Admin => permissions & ADMINISTRATOR != 0,
         Self::Staff => permissions & STAFF != 0,
         Self::Mod => permissions & MOD != 0,
         Self::VcMod => permissions & VC_MOD != 0,
         Self::ChatMod => permissions & CHAT_MOD != 0,
      }
   }
}

/// One rule a channel sets over the server's own permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
   pub id:     u64,
   /// For one member, not a role.
   pub member: bool,
   pub allow:  u64,
   pub deny:   u64,
}

/// What `user` may do with `base` from their roles and a channel's `rules`, in Discord's order:
/// @everyone's rule, then every role's together, then the member's own.
fn in_channel(user: u64, guild: u64, member_roles: &[u64], base: u64, rules: &[Overwrite]) -> u64 {
   if base & ADMINISTRATOR != 0 {
      return u64::MAX;
   }
   let mut allowed = base;
   if let Some(rule) = rules.iter().find(|rule| !rule.member && rule.id == guild) {
      allowed = (allowed & !rule.deny) | rule.allow;
   }
   let (allow, deny) = rules
      .iter()
      .filter(|rule| !rule.member && rule.id != guild && member_roles.contains(&rule.id))
      .fold((0, 0), |(allow, deny), rule| (allow | rule.allow, deny | rule.deny));
   allowed = (allowed & !deny) | allow;
   if let Some(rule) = rules.iter().find(|rule| rule.member && rule.id == user) {
      allowed = (allowed & !rule.deny) | rule.allow;
   }
   allowed
}

/// The first wanted tag that fits `user` on server `guild` (owned by `owner`) with
/// `member_roles`, given each role's permissions and the open channel's `rules`,
/// or none. An owner whose own tag is off gets none, since every other tag fits an owner.
#[must_use]
pub fn tag(
   user: u64,
   guild: u64,
   owner: Option<u64>,
   member_roles: &[u64],
   roles: &HashMap<u64, u64>,
   rules: &[Overwrite],
   wanted: impl Fn(Tag) -> bool,
) -> Option<Tag> {
   if owner == Some(user) {
      return wanted(Tag::Owner).then_some(Tag::Owner);
   }
   let everyone = roles.get(&guild).copied().unwrap_or(0);
   let permissions = member_roles.iter().filter_map(|id| roles.get(id)).fold(everyone, |all, role| all | role);
   let permissions = in_channel(user, guild, member_roles, permissions, rules);
   Tag::MEMBER.into_iter().filter(|tag| wanted(*tag)).find(|tag| tag.fits(permissions))
}

/// The cache's key for an id: 20 digits, zero-padded.
#[must_use]
pub fn key(id: u64) -> String {
   format!("{id:020}")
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

   fn roles() -> HashMap<u64, u64> {
      HashMap::from([(1, 0), (10, ADMINISTRATOR), (11, 1 << 5), (12, 1 << 13), (13, 1 << 22), (14, 1 << 40)])
   }

   fn all(_: Tag) -> bool {
      true
   }

   #[test]
   fn each_tag_by_its_permission() {
      assert_eq!(tag(5, 1, Some(5), &[], &roles(), &[], all), Some(Tag::Owner));
      assert_eq!(tag(5, 1, None, &[10], &roles(), &[], all), Some(Tag::Admin));
      assert_eq!(tag(5, 1, None, &[11], &roles(), &[], all), Some(Tag::Staff));
      assert_eq!(tag(5, 1, None, &[12], &roles(), &[], all), Some(Tag::Mod));
      assert_eq!(tag(5, 1, None, &[13], &roles(), &[], all), Some(Tag::VcMod));
      assert_eq!(tag(5, 1, None, &[14], &roles(), &[], all), Some(Tag::ChatMod));
      assert_eq!(tag(5, 1, None, &[], &roles(), &[], all), None);
   }

   #[test]
   fn first_that_fits_wins_and_switches_skip() {
      assert_eq!(tag(5, 1, None, &[12, 14], &roles(), &[], all), Some(Tag::Mod));
      assert_eq!(tag(5, 1, None, &[12, 14], &roles(), &[], |tag| tag != Tag::Mod), Some(Tag::ChatMod));
      assert_eq!(tag(5, 1, Some(5), &[10], &roles(), &[], |tag| tag != Tag::Owner), None);
   }

   #[test]
   fn channel_rules_count() {
      let rule = |id, member, allow, deny| Overwrite { id, member, allow, deny };
      assert_eq!(tag(5, 1, None, &[12], &roles(), &[rule(12, false, 0, 1 << 13)], all), None);
      assert_eq!(tag(5, 1, None, &[], &roles(), &[rule(5, true, 1 << 13, 0)], all), Some(Tag::Mod));
      assert_eq!(tag(5, 1, None, &[], &roles(), &[rule(6, true, 1 << 13, 0)], all), None);
      assert_eq!(tag(5, 1, None, &[10], &roles(), &[rule(5, true, 0, ADMINISTRATOR)], all), Some(Tag::Admin));
   }

   #[test]
   fn everyone_role_counts() {
      let mut roles = roles();
      roles.insert(1, 1 << 24);
      assert_eq!(tag(5, 1, None, &[], &roles, &[], all), Some(Tag::VcMod));
   }

   #[test]
   fn padded_keys() {
      assert_eq!(key(42), "00000000000000000042");
   }
}
