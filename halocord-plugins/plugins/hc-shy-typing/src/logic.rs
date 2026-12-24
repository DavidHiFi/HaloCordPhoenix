//! Whether typing may show in a channel. Kept free of the SDK so it tests on the host.

use std::collections::{
   HashMap,
   HashSet,
};

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// Unix milliseconds message `id` was sent at.
pub fn sent_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

#[derive(Clone, Copy)]
pub struct Rules {
   pub voice:        bool,
   pub server_secs:  u64,
   pub private_secs: u64,
}

/// What the plugin has seen of your own messages and calls.
#[derive(Default)]
pub struct Seen {
   last:    HashMap<u64, u64>,
   private: HashSet<u64>,
   voice:   Option<u64>,
}

impl Seen {
   /// One of your messages in `channel`, sent at `ms`.
   pub fn spoke(&mut self, channel: u64, ms: u64) {
      let last = self.last.entry(channel).or_insert(ms);
      *last = (*last).max(ms);
   }

   pub fn mark_private(&mut self, channel: u64) {
      self.private.insert(channel);
   }

   pub fn set_voice(&mut self, channel: Option<u64>) {
      self.voice = channel;
   }

   /// Whether typing in `channel` at `now` may reach others.
   pub fn allows(&self, channel: u64, now: u64, rules: Rules) -> bool {
      if rules.voice && self.voice == Some(channel) {
         return true;
      }
      let private = self.private.contains(&channel);
      let secs = if private { rules.private_secs } else { rules.server_secs };
      let since = now.saturating_sub(secs.saturating_mul(1000));
      self.last.get(&channel).is_some_and(|last| *last > since)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const RULES: Rules = Rules { voice: true, server_secs: 300, private_secs: 86_400 };
   const NOW: u64 = 1_800_000_000_000;

   #[test]
   fn recent_message_allows() {
      let mut seen = Seen::default();
      assert!(!seen.allows(5, NOW, RULES));
      seen.spoke(5, NOW - 200_000);
      assert!(seen.allows(5, NOW, RULES));
      assert!(!seen.allows(5, NOW + 200_000, RULES));
   }

   #[test]
   fn keeps_the_newest() {
      let mut seen = Seen::default();
      seen.spoke(5, NOW - 10_000);
      seen.spoke(5, NOW - 900_000);
      assert!(seen.allows(5, NOW, RULES));
   }

   #[test]
   fn dms_wait_longer() {
      let mut seen = Seen::default();
      seen.spoke(6, NOW - 3_600_000);
      assert!(!seen.allows(6, NOW, RULES));
      seen.mark_private(6);
      assert!(seen.allows(6, NOW, RULES));
   }

   #[test]
   fn voice_channel_always_allows() {
      let mut seen = Seen::default();
      seen.set_voice(Some(7));
      assert!(seen.allows(7, NOW, RULES));
      assert!(!seen.allows(7, NOW, Rules { voice: false, ..RULES }));
   }

   #[test]
   fn reads_time_from_id() {
      let id = (1_717_256_061_250 - DISCORD_EPOCH) << 22;
      assert_eq!(sent_ms(id), 1_717_256_061_250);
   }
}
