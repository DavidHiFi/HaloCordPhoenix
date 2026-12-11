//! Halo's private build: the server of the channel on screen, for
//! `Platform::here`, which otherwise never names one on desktop. Phoenix keys a
//! channel's cache row `<guild:020>:<channel:020>`, with a zero server for DMs.

use std::{
   collections::HashMap,
   path::Path,
   sync::{
      Mutex,
      PoisonError,
   },
};

/// Channels already looked up: the server holding each, none for a DM. A
/// channel's server never changes, so answers stay; the map starts over past
/// this many.
const KEPT: usize = 4096;
static KNOWN: Mutex<Option<HashMap<u64, Option<u64>>>> = Mutex::new(None);

/// What a channel row's key says: `Some(Some(server))`, `Some(None)` for a
/// DM, or `None` when it isn't `channel`'s key.
fn guild_of_key(key: &str, channel: u64) -> Option<Option<u64>> {
   let (guild, rest) = key.split_once(':')?;
   if rest.parse::<u64>().ok()? != channel {
      return None;
   }
   let guild = guild.parse::<u64>().ok()?;
   Some((guild != 0).then_some(guild))
}

/// The server holding `channel`, from its cache row; none for a DM or a
/// channel the cache doesn't hold (yet: that isn't remembered).
pub fn guild(database: &Path, channel: u64) -> Option<u64> {
   if let Some(known) = KNOWN
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
      .and_then(|known| known.get(&channel).copied())
   {
      return known;
   }
   let rows = phoenix_runtime::store::query(
      database,
      "SELECT k FROM channels WHERE k LIKE ? LIMIT 1",
      &[format!("%:{channel:020}")],
   )
   .ok()?;
   let found = guild_of_key(rows.first("k")?.text()?, channel)?;
   let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
   let known = known.get_or_insert_with(HashMap::new);
   if known.len() >= KEPT {
      known.clear();
   }
   known.insert(channel, found);
   found
}

#[cfg(test)]
mod tests {
   use super::guild_of_key;

   #[test]
   fn the_server_comes_from_the_channel_rows_key() {
      let key = format!("{:020}:{:020}", 81_384_788_765_712_384_u64, 7_u64);
      assert_eq!(guild_of_key(&key, 7), Some(Some(81_384_788_765_712_384)));
      // DMs are kept under server zero.
      assert_eq!(guild_of_key(&format!("{:020}:{:020}", 0, 7), 7), Some(None));
      // Another channel's key, or no key at all, says nothing.
      assert_eq!(guild_of_key(&key, 8), None);
      assert_eq!(guild_of_key("garbage", 7), None);
      assert_eq!(guild_of_key("x:7", 7), None);
   }
}
