//! Who sits in which voice channel, with no Sunbird calls, so it tests on the host.

use std::collections::HashMap;

/// A server, or 0 for DM and group calls.
pub type Guild = u64;

#[derive(Default)]
pub struct Voice {
   seats:  HashMap<(Guild, u64), u64>,
   counts: HashMap<u64, u32>,
}

impl Voice {
   /// Moves `user` in `guild` to `channel`, or out of voice with none, and
   /// returns the channels whose count changed.
   pub fn set(&mut self, guild: Guild, user: u64, channel: Option<u64>) -> Vec<u64> {
      let old = match channel {
         Some(channel) => self.seats.insert((guild, user), channel),
         None => self.seats.remove(&(guild, user)),
      };
      if old == channel {
         return Vec::new();
      }
      let mut changed = Vec::with_capacity(2);
      if let Some(old) = old {
         self.leave(old);
         changed.push(old);
      }
      if let Some(new) = channel {
         *self.counts.entry(new).or_default() += 1;
         changed.push(new);
      }
      changed
   }

   fn leave(&mut self, channel: u64) {
      if let Some(count) = self.counts.get_mut(&channel) {
         *count = count.saturating_sub(1);
         if *count == 0 {
            self.counts.remove(&channel);
         }
      }
   }

   /// Forgets every seat in `guild`, as when it goes away or is sent again
   /// whole, and returns the channels that emptied.
   pub fn clear_guild(&mut self, guild: Guild) -> Vec<u64> {
      let gone: Vec<_> = self
         .seats
         .iter()
         .filter(|((seat_guild, _), _)| *seat_guild == guild)
         .map(|(&key, &channel)| (key, channel))
         .collect();
      let mut changed = Vec::with_capacity(gone.len());
      for (key, channel) in gone {
         self.seats.remove(&key);
         self.leave(channel);
         if !changed.contains(&channel) {
            changed.push(channel);
         }
      }
      changed
   }

   pub fn clear(&mut self) {
      self.seats.clear();
      self.counts.clear();
   }

   #[must_use]
   pub fn count(&self, channel: u64) -> u32 {
      self.counts.get(&channel).copied().unwrap_or(0)
   }
}

/// `count` as the label, or `count/limit` when the channel has a user limit.
#[must_use]
pub fn label(count: u32, limit: Option<u32>) -> String {
   match limit.filter(|&limit| limit > 0) {
      Some(limit) => format!("{count}/{limit}"),
      None => count.to_string(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn joins_moves_and_leaves() {
      let mut voice = Voice::default();
      assert_eq!(voice.set(1, 10, Some(100)), vec![100]);
      assert_eq!(voice.set(1, 11, Some(100)), vec![100]);
      assert_eq!(voice.count(100), 2);
      assert_eq!(voice.set(1, 10, Some(100)), Vec::<u64>::new());
      assert_eq!(voice.set(1, 10, Some(200)), vec![100, 200]);
      assert_eq!((voice.count(100), voice.count(200)), (1, 1));
      assert_eq!(voice.set(1, 11, None), vec![100]);
      assert_eq!(voice.count(100), 0);
      assert_eq!(voice.set(1, 99, None), Vec::<u64>::new());
   }

   #[test]
   fn guilds_are_apart() {
      let mut voice = Voice::default();
      voice.set(1, 10, Some(100));
      voice.set(2, 10, Some(300));
      voice.set(0, 10, Some(500));
      assert_eq!(voice.clear_guild(1), vec![100]);
      assert_eq!((voice.count(100), voice.count(300), voice.count(500)), (0, 1, 1));
   }

   #[test]
   fn labels() {
      assert_eq!(label(3, None), "3");
      assert_eq!(label(3, Some(10)), "3/10");
      assert_eq!(label(3, Some(0)), "3");
   }
}
