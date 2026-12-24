//! Which server owner gets a crown, kept apart from the host so it can be tested.

use std::collections::HashMap;

/// Most servers remembered at once; Discord allows 200, or 500 with Nitro.
pub const MOST_GUILDS: usize = 1000;

/// Discord's own crown color.
pub const CROWN: u32 = 0xFFFA_A61A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guild {
   pub owner: u64,
   /// Discord's `large` flag, set on servers past the member list threshold.
   pub large: bool,
}

/// Server owners by server id, emptied when full so it never grows past `MOST_GUILDS`.
#[derive(Default)]
pub struct Owners {
   guilds: HashMap<u64, Guild>,
}

impl Owners {
   pub fn put(&mut self, guild: u64, info: Guild) {
      if self.guilds.len() >= MOST_GUILDS && !self.guilds.contains_key(&guild) {
         self.guilds.clear();
      }
      self.guilds.insert(guild, info);
   }

   pub fn forget(&mut self, guild: u64) {
      self.guilds.remove(&guild);
   }

   pub fn clear(&mut self) {
      self.guilds.clear();
   }

   pub fn get(&self, guild: u64) -> Option<Guild> {
      self.guilds.get(&guild).copied()
   }

   #[cfg(test)]
   pub fn len(&self) -> usize {
      self.guilds.len()
   }
}

/// Whether `user` gets a crown in `guild`. With `only_large`, servers small enough for Discord to
/// draw its own crown are left alone so it never shows twice.
pub fn crowned(owners: &Owners, guild: Option<u64>, user: u64, only_large: bool) -> bool {
   let Some(info) = guild.and_then(|guild| owners.get(guild)) else {
      return false;
   };
   info.owner == user && (info.large || !only_large)
}

/// `#rrggbb`, `rrggbb` or `#rgb` as opaque ARGB.
pub fn hex(text: &str) -> Option<u32> {
   let digits = text.trim().trim_start_matches('#');
   let full = match digits.len() {
      3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
      6 => digits.to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&full, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn crowns_only_the_owner() {
      let mut owners = Owners::default();
      owners.put(10, Guild { owner: 7, large: true });
      assert!(crowned(&owners, Some(10), 7, true));
      assert!(!crowned(&owners, Some(10), 8, true));
      assert!(!crowned(&owners, None, 7, false));
      assert!(!crowned(&owners, Some(11), 7, false));
   }

   #[test]
   fn leaves_small_servers_to_discord() {
      let mut owners = Owners::default();
      owners.put(10, Guild { owner: 7, large: false });
      assert!(!crowned(&owners, Some(10), 7, true));
      assert!(crowned(&owners, Some(10), 7, false));
      owners.forget(10);
      assert!(!crowned(&owners, Some(10), 7, false));
   }

   #[test]
   fn caps_and_reads_colors() {
      let mut owners = Owners::default();
      for guild in 0..MOST_GUILDS as u64 + 5 {
         owners.put(guild, Guild { owner: 1, large: false });
      }
      assert!(owners.len() <= MOST_GUILDS);
      owners.clear();
      assert_eq!(owners.len(), 0);
      assert_eq!(hex("#faa61a"), Some(CROWN));
      assert_eq!(hex("fff"), Some(0xFFFF_FFFF));
      assert_eq!(hex("nope"), None);
   }
}
