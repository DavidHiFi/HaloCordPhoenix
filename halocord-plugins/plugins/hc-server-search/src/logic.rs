//! Matching, ranking, channel access and landing for the search dialog. Only
//! std, so the tests run on the host.

use std::collections::HashMap;

/// Discord's VIEW_CHANNEL bit.
pub const VIEW_CHANNEL: u64 = 1 << 10;
/// Discord's ADMINISTRATOR bit.
pub const ADMINISTRATOR: u64 = 1 << 3;
/// Channel types the search offers: text, announcement, forum and media. Voice,
/// stage, categories and threads are left out.
pub const SEARCHED_TYPES: [i64; 4] = [0, 5, 15, 16];
/// Fewest and most results the dialog draws.
pub const FEWEST: usize = 1;
pub const MOST: usize = 200;

/// Which kinds of results a query asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
   All,
   Servers,
   Channels,
}

/// Splits Discord's quick switcher prefixes off a query: `*` for servers only,
/// `#` for channels only. The rest is trimmed and lower-cased.
#[must_use]
pub fn parse_query(query: &str) -> (Mode, String) {
   let query = query.trim_start();
   let (mode, rest) = match query.chars().next() {
      Some('*') => (Mode::Servers, &query[1..]),
      Some('#') => (Mode::Channels, &query[1..]),
      _ => (Mode::All, query),
   };
   (mode, rest.trim().to_lowercase())
}

#[must_use]
pub fn searches_channels(mode: Mode, needle: &str, include_channels: bool) -> bool {
   !needle.is_empty() && (mode == Mode::Channels || (mode == Mode::All && include_channels))
}

/// How well `name` matches `needle` (both lower-case), best first: 0 exact,
/// 1 starts with it, 2 a word starts with it, 3 holds it anywhere. None when it
/// does not match.
#[must_use]
fn rank(name: &str, needle: &str) -> Option<u8> {
   let Some(first) = needle.chars().next() else {
      return Some(3);
   };
   if name == needle {
      return Some(0);
   }
   if name.starts_with(needle) {
      return Some(1);
   }
   let mut offset = 0;
   while let Some(at) = name[offset..].find(needle) {
      let at = offset + at;
      let before = name[..at].chars().next_back();
      if before.is_none_or(|c| !c.is_alphanumeric()) {
         return Some(2);
      }
      // Overlapping matches can still start after punctuation.
      offset = at + first.len_utf8();
   }
   (offset != 0).then_some(3)
}

/// A server or channel that matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
   pub guild:   u64,
   /// The channel, or none for a server.
   pub channel: Option<u64>,
   pub name:    String,
   /// The server's name, for a channel.
   pub server:  String,
}

struct Name {
   display: String,
   folded:  String,
}

impl From<String> for Name {
   fn from(display: String) -> Self {
      Self {
         folded: display.to_lowercase(),
         display,
      }
   }
}

struct Match<'a> {
   rank:    u8,
   guild:   u64,
   channel: Option<u64>,
   name:    &'a Name,
   server:  Option<&'a Name>,
}

impl Match<'_> {
   fn order(&self) -> (u8, bool, &str, Option<&str>, Option<u64>, u64) {
      (
         self.rank,
         self.channel.is_some(),
         &self.name.folded,
         self.server.map(|name| name.folded.as_str()),
         self.channel,
         self.guild,
      )
   }
}

#[derive(Default)]
pub struct Index {
   servers:  HashMap<u64, Name>,
   channels: Vec<(u64, u64, Name)>,
}

impl Index {
   pub fn add_server(&mut self, id: u64, name: String) {
      self.servers.insert(id, name.into());
   }

   pub fn set_channels(&mut self, channels: Vec<(u64, u64, String)>) {
      self.channels = channels
         .into_iter()
         .filter(|(guild, ..)| self.servers.contains_key(guild))
         .map(|(guild, channel, name)| (guild, channel, name.into()))
         .collect();
   }

   /// Rank the whole index before applying the display limit. Only the rows
   /// being displayed need copies of their names.
   #[must_use]
   pub fn hits(&self, mode: Mode, needle: &str, include_channels: bool, most: usize) -> Vec<Hit> {
      let mut matches = Vec::new();
      if mode != Mode::Channels {
         matches.extend(self.servers.iter().filter_map(|(&guild, name)| {
            Some(Match {
               rank: rank(&name.folded, needle)?,
               guild,
               channel: None,
               name,
               server: None,
            })
         }));
      }
      if searches_channels(mode, needle, include_channels) {
         matches.extend(self.channels.iter().filter_map(|(guild, channel, name)| {
            let rank = rank(&name.folded, needle)?;
            let server = self.servers.get(guild)?;
            Some(Match {
               rank,
               guild: *guild,
               channel: Some(*channel),
               name,
               server: Some(server),
            })
         }));
      }
      let order = |a: &Match<'_>, b: &Match<'_>| a.order().cmp(&b.order());
      if matches.len() > most {
         matches.select_nth_unstable_by(most, order);
         matches.truncate(most);
      }
      matches.sort_unstable_by(order);
      matches
         .into_iter()
         .map(|hit| {
            Hit {
               guild:   hit.guild,
               channel: hit.channel,
               name:    hit.name.display.clone(),
               server:  hit
                  .server
                  .map_or_else(String::new, |name| name.display.clone()),
            }
         })
         .collect()
   }
}

/// The "Most results" setting as a count, kept between `FEWEST` and `MOST`.
#[must_use]
pub fn most(setting: f64) -> usize {
   if !setting.is_finite() {
      return 50;
   }
   (setting.round().max(FEWEST as f64) as usize).min(MOST)
}

/// The cache's key for an id: twenty digits, zero padded.
#[must_use]
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

#[must_use]
pub fn channel_ids(key: &str) -> Option<(u64, u64)> {
   let (guild, channel) = key.split_once(':')?;
   let (guild, channel) = (guild.parse().ok()?, channel.parse().ok()?);
   (guild != 0 && channel != 0).then_some((guild, channel))
}

/// Reads a permission number Discord sends as a decimal string.
#[must_use]
pub fn bits(text: &str) -> Option<u64> {
   text.trim().parse().ok()
}

/// One permission overwrite on a channel. `member` is true for a person, false
/// for a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
   pub id:     u64,
   pub member: bool,
   pub allow:  u64,
   pub deny:   u64,
}

/// What the dialog knows about the user in one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
   /// The server's base permissions for the user: @everyone plus every role
   /// they hold.
   pub base:  u64,
   pub owner: bool,
   /// Role ids the user holds, without @everyone.
   pub roles: Vec<u64>,
   /// True when the cache contains the roles and their permission bits.
   pub known: bool,
}

impl Access {
   #[must_use]
   pub fn unrestricted(&self) -> bool {
      self.owner || self.base & ADMINISTRATOR != 0
   }

   #[must_use]
   pub fn from_roles(
      guild: u64,
      owner: bool,
      role_bits: &HashMap<u64, u64>,
      roles: Option<Vec<u64>>,
   ) -> Self {
      let everyone = role_bits.get(&guild).copied();
      let Some(roles) = roles else {
         return Self {
            owner,
            ..Self::default()
         };
      };
      let mut known = everyone.is_some();
      let mut base = everyone.unwrap_or_default();
      for role in &roles {
         if let Some(bits) = role_bits.get(role) {
            base |= bits;
         } else {
            known = false;
         }
      }
      Self {
         base,
         owner,
         roles,
         known,
      }
   }
}

/// True when `access` lets the user see a channel with these overwrites.
/// `guild` is also the @everyone role's id.
#[must_use]
pub fn can_view(access: &Access, guild: u64, me: u64, overwrites: &[Overwrite]) -> bool {
   if access.unrestricted() {
      return true;
   }
   if !access.known {
      return false;
   }
   let mut perms = access.base;
   if let Some(everyone) = overwrites.iter().find(|o| !o.member && o.id == guild) {
      perms = (perms & !everyone.deny) | everyone.allow;
   }
   let (mut allow, mut deny) = (0, 0);
   for o in overwrites
      .iter()
      .filter(|o| !o.member && o.id != guild && access.roles.contains(&o.id))
   {
      allow |= o.allow;
      deny |= o.deny;
   }
   perms = (perms & !deny) | allow;
   if let Some(mine) = overwrites.iter().find(|o| o.member && o.id == me) {
      perms = (perms & !mine.deny) | mine.allow;
   }
   perms & VIEW_CHANNEL != 0
}

/// Where pressing a server goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
   /// The channel last open there, which Discord picks itself. Picked here, it
   /// falls back to the first.
   Last,
   /// The first channel in the list the user can see.
   First,
   /// The server's system messages channel, else the first.
   System,
   /// The server's rules channel, else the first.
   Rules,
}

/// A channel the landing can pick, with where it sits in the channel list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
   pub id:              u64,
   pub position:        i64,
   /// The category's position, or none for a channel outside any category.
   pub parent_position: Option<i64>,
   pub visible:         bool,
}

/// The channel a server press lands on, from the channels the user can see, or
/// none when there is none. Channels outside a category come first, as in
/// Discord's list.
#[must_use]
pub fn landing(
   spots: &[Spot],
   landing: Landing,
   system: Option<u64>,
   rules: Option<u64>,
) -> Option<u64> {
   let wanted = match landing {
      Landing::Last | Landing::First => None,
      Landing::System => system,
      Landing::Rules => rules,
   };
   if let Some(wanted) = wanted
      && spots.iter().any(|s| s.id == wanted && s.visible)
   {
      return Some(wanted);
   }
   spots
      .iter()
      .filter(|s| s.visible)
      .min_by_key(|s| {
         (
            s.parent_position.is_some(),
            s.parent_position.unwrap_or(0),
            s.position,
            s.id,
         )
      })
      .map(|s| s.id)
}

/// The text a result button shows.
#[must_use]
pub fn label(hit: &Hit) -> String {
   match hit.channel {
      Some(_) => format!("#{}  ({})", hit.name, hit.server),
      None => hit.name.clone(),
   }
}

/// The keys of a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

/// `text` like `Ctrl+Shift+F` as keys, or none when it is empty, has more than
/// one plain key, or has no Ctrl or Alt, which Sunbird needs for a shortcut.
#[must_use]
pub fn shortcut(text: &str) -> Option<Keys> {
   let mut keys = Keys {
      key:   String::new(),
      ctrl:  false,
      shift: false,
      alt:   false,
   };
   for part in text
      .split('+')
      .map(str::trim)
      .filter(|part| !part.is_empty())
   {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_uppercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn shortcut_reads() {
      let keys = shortcut("ctrl + shift + f").expect("keys");
      assert_eq!(
         (keys.key.as_str(), keys.ctrl, keys.shift, keys.alt),
         ("F", true, true, false)
      );
      assert_eq!(shortcut("shift+f"), None);
      assert_eq!(shortcut("ctrl+f+g"), None);
      assert_eq!(shortcut(""), None);
   }

   fn hit(name: &str, channel: Option<u64>) -> Hit {
      Hit {
         guild: 1,
         channel,
         name: name.to_owned(),
         server: "S".to_owned(),
      }
   }

   #[test]
   fn prefixes_pick_the_mode() {
      assert_eq!(
         parse_query("  *Gaming "),
         (Mode::Servers, "gaming".to_owned())
      );
      assert_eq!(
         parse_query("#General"),
         (Mode::Channels, "general".to_owned())
      );
      assert_eq!(parse_query("halo"), (Mode::All, "halo".to_owned()));
      assert_eq!(parse_query(""), (Mode::All, String::new()));
      assert_eq!(parse_query("#"), (Mode::Channels, String::new()));
   }

   #[test]
   fn ranks_exact_then_prefix_then_word_then_inside() {
      assert_eq!(rank("general", "general"), Some(0));
      assert_eq!(rank("general-chat", "gen"), Some(1));
      assert_eq!(rank("off-topic", "topic"), Some(2));
      assert_eq!(rank("halo fans", "fans"), Some(2));
      assert_eq!(rank("screenshots", "shot"), Some(3));
      assert_eq!(rank("music", "zzz"), None);
      assert_eq!(rank("anything", ""), Some(3));
   }

   #[test]
   fn word_start_finds_a_later_match() {
      assert_eq!(rank("catcat cat", "cat"), Some(1));
      assert_eq!(rank("xcat cat", "cat"), Some(2));
      assert_eq!(rank("x---", "--"), Some(2));
   }

   #[test]
   fn sorts_by_rank_then_servers_then_name_and_caps() {
      let mut index = Index::default();
      index.add_server(1, "x-z".to_owned());
      index.add_server(2, "x".to_owned());
      index.set_channels(vec![(1, 5, "x-b".to_owned()), (1, 6, "x-a".to_owned())]);
      let hits = index.hits(Mode::All, "x", true, 3);
      let names: Vec<&str> = hits.iter().map(|h| h.name.as_str()).collect();
      assert_eq!(names, ["x", "x-z", "x-a"]);
   }

   #[test]
   fn finds_unicode_and_literal_punctuation_in_channels() {
      let mut index = Index::default();
      index.add_server(1, "Halo Fans".to_owned());
      index.set_channels(vec![
         (1, 3, "ÉQUIPE_%".to_owned()),
         (1, 4, "ÉquipeAB".to_owned()),
      ]);
      let (mode, needle) = parse_query("# équipe_%");
      let hits = index.hits(mode, &needle, false, 10);
      assert_eq!(hits.len(), 1);
      assert_eq!(hits[0].channel, Some(3));
      assert_eq!(label(&hits[0]), "#ÉQUIPE_%  (Halo Fans)");
   }

   #[test]
   fn better_matches_survive_a_large_candidate_list() {
      let mut index = Index::default();
      index.add_server(1, "Fans".to_owned());
      let mut channels: Vec<_> = (1..=1_200)
         .map(|id| (1, id, format!("general-{id}")))
         .collect();
      channels.push((1, 1_201, "general".to_owned()));
      index.set_channels(channels);
      let hits = index.hits(Mode::All, "general", true, 1);
      assert_eq!(hits[0].channel, Some(1_201));
   }

   #[test]
   fn repeated_queries_respect_modes_and_channel_setting() {
      let mut index = Index::default();
      index.add_server(2, "Lobby".to_owned());
      index.add_server(1, "lobby".to_owned());
      index.set_channels(vec![(1, 3, "lobby".to_owned()), (9, 4, "lobby".to_owned())]);
      let hits = index.hits(Mode::All, "lobby", true, 10);
      assert_eq!(hits.iter().map(|hit| hit.guild).collect::<Vec<_>>(), [
         1, 2, 1
      ]);
      assert_eq!(index.hits(Mode::All, "lobby", false, 10), hits[..2]);
      assert_eq!(index.hits(Mode::Servers, "lobby", true, 10), hits[..2]);
      assert_eq!(index.hits(Mode::Channels, "lobby", false, 10), hits[2..]);
      assert!(index.hits(Mode::Channels, "", true, 10).is_empty());
      assert_eq!(index.hits(Mode::All, "", true, 10), hits[..2]);
   }

   #[test]
   fn most_is_clamped() {
      assert_eq!(most(50.0), 50);
      assert_eq!(most(0.0), 1);
      assert_eq!(most(-4.0), 1);
      assert_eq!(most(5000.0), 200);
      assert_eq!(most(f64::NAN), 50);
      assert_eq!(most(7.6), 8);
   }

   #[test]
   fn keys_are_padded() {
      assert_eq!(key(42), "00000000000000000042");
      assert_eq!(
         channel_ids("00000000000000000001:00000000000000000002"),
         Some((1, 2))
      );
      assert_eq!(channel_ids("00000000000000000002"), None);
      assert_eq!(channel_ids("0:2"), None);
   }

   #[test]
   fn bits_read_strings() {
      assert_eq!(bits("1024"), Some(1024));
      assert_eq!(bits(" 8 "), Some(8));
      assert_eq!(bits("nope"), None);
   }

   fn access(base: u64, roles: Vec<u64>) -> Access {
      Access {
         base,
         owner: false,
         roles,
         known: true,
      }
   }

   const GUILD: u64 = 100;
   const ME: u64 = 7;

   #[test]
   fn base_adds_roles_and_missing_role_details_hide_unverified_channels() {
      let bits = HashMap::from([(GUILD, VIEW_CHANNEL), (1, 1), (2, 2)]);
      let access = Access::from_roles(GUILD, false, &bits, Some(vec![1, 2]));
      assert_eq!(access.base, VIEW_CHANNEL | 3);
      assert!(can_view(&access, GUILD, ME, &[]));
      let incomplete = Access::from_roles(GUILD, false, &bits, Some(vec![1, 3]));
      assert!(!can_view(&incomplete, GUILD, ME, &[]));
      let no_member = Access::from_roles(GUILD, false, &bits, None);
      assert!(!can_view(&no_member, GUILD, ME, &[]));
   }

   #[test]
   fn sees_a_plain_channel_with_view() {
      assert!(can_view(&access(VIEW_CHANNEL, vec![]), GUILD, ME, &[]));
      assert!(!can_view(&access(0, vec![]), GUILD, ME, &[]));
   }

   #[test]
   fn everyone_deny_hides_and_role_allow_shows() {
      let deny_all = Overwrite {
         id:     GUILD,
         member: false,
         allow:  0,
         deny:   VIEW_CHANNEL,
      };
      let role_allow = Overwrite {
         id:     55,
         member: false,
         allow:  VIEW_CHANNEL,
         deny:   0,
      };
      assert!(!can_view(&access(VIEW_CHANNEL, vec![]), GUILD, ME, &[
         deny_all
      ]));
      assert!(can_view(&access(VIEW_CHANNEL, vec![55]), GUILD, ME, &[
         deny_all, role_allow
      ]));
      assert!(!can_view(&access(VIEW_CHANNEL, vec![56]), GUILD, ME, &[
         deny_all, role_allow
      ]));
   }

   #[test]
   fn role_allow_beats_role_deny_and_member_beats_roles() {
      let a = Overwrite {
         id:     1,
         member: false,
         allow:  VIEW_CHANNEL,
         deny:   0,
      };
      let b = Overwrite {
         id:     2,
         member: false,
         allow:  0,
         deny:   VIEW_CHANNEL,
      };
      assert!(can_view(&access(0, vec![1, 2]), GUILD, ME, &[a, b]));
      let me_deny = Overwrite {
         id:     ME,
         member: true,
         allow:  0,
         deny:   VIEW_CHANNEL,
      };
      assert!(!can_view(&access(0, vec![1]), GUILD, ME, &[a, me_deny]));
      let me_allow = Overwrite {
         id:     ME,
         member: true,
         allow:  VIEW_CHANNEL,
         deny:   0,
      };
      assert!(can_view(&access(0, vec![2]), GUILD, ME, &[b, me_allow]));
   }

   #[test]
   fn owner_and_admin_bypass_overwrites_but_unknown_access_hides_channels() {
      let deny_all = Overwrite {
         id:     GUILD,
         member: false,
         allow:  0,
         deny:   VIEW_CHANNEL,
      };
      let mut owner = access(0, vec![]);
      owner.owner = true;
      assert!(can_view(&owner, GUILD, ME, &[deny_all]));
      assert!(can_view(&access(ADMINISTRATOR, vec![]), GUILD, ME, &[
         deny_all
      ]));
      assert!(!can_view(&Access::default(), GUILD, ME, &[deny_all]));
      assert!(!can_view(&Access::default(), GUILD, ME, &[]));
   }

   fn spot(id: u64, position: i64, parent_position: Option<i64>, visible: bool) -> Spot {
      Spot {
         id,
         position,
         parent_position,
         visible,
      }
   }

   #[test]
   fn landing_prefers_loose_channels_then_category_order() {
      let spots = [
         spot(1, 0, Some(1), true),
         spot(2, 5, None, true),
         spot(3, 0, Some(0), true),
      ];
      assert_eq!(landing(&spots, Landing::First, None, None), Some(2));
      let spots = [
         spot(1, 0, Some(1), true),
         spot(3, 2, Some(0), true),
         spot(4, 1, Some(0), true),
      ];
      assert_eq!(landing(&spots, Landing::First, None, None), Some(4));
   }

   #[test]
   fn landing_skips_hidden_and_falls_back() {
      let spots = [
         spot(1, 0, None, false),
         spot(2, 1, None, true),
         spot(9, 3, None, true),
      ];
      assert_eq!(landing(&spots, Landing::First, None, None), Some(2));
      assert_eq!(landing(&spots, Landing::System, Some(9), None), Some(9));
      assert_eq!(landing(&spots, Landing::Rules, Some(9), Some(1)), Some(2));
      assert_eq!(landing(&spots, Landing::Rules, None, None), Some(2));
      assert_eq!(
         landing(&[spot(1, 0, None, false)], Landing::First, None, None),
         None
      );
   }

   #[test]
   fn labels_show_the_server_for_channels() {
      assert_eq!(label(&hit("general", Some(3))), "#general  (S)");
      assert_eq!(label(&hit("Halo", None)), "Halo");
   }
}
