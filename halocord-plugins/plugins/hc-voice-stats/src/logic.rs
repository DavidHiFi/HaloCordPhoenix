//! Voice time per person, counted while they share your voice channel.

use std::collections::HashMap;

/// `seconds` as VoiceStats wrote it: "1h 2m 3s", "2m 3s" or "3s".
pub fn format_duration(seconds: u64) -> String {
   let hours = seconds / 3600;
   let minutes = seconds % 3600 / 60;
   let rest = seconds % 60;
   if hours > 0 {
      format!("{hours}h {minutes}m {rest}s")
   } else if minutes > 0 {
      format!("{minutes}m {rest}s")
   } else {
      format!("{rest}s")
   }
}

#[derive(Default)]
pub struct Stats {
   /// Seconds counted so far, per person.
   pub totals:  HashMap<u64, u64>,
   /// When each person in your channel started counting, in ms.
   pub starts:  HashMap<u64, u64>,
   /// The voice channel you are in, while you are in one.
   pub tracked: Option<u64>,
}

impl Stats {
   /// Banks the time running for everyone in your channel and starts them
   /// counting again.
   pub fn flush(&mut self, now: u64, cap: usize) {
      for (user, start) in &mut self.starts {
         let earned = now.saturating_sub(*start) / 1000;
         *self.totals.entry(*user).or_default() += earned;
         *start += earned * 1000;
      }
      self.trim(cap);
   }

   /// You joined `channel`, where `others` already are.
   pub fn start(&mut self, channel: u64, others: &[u64], now: u64) {
      self.tracked = Some(channel);
      for &user in others {
         self.starts.insert(user, now);
      }
   }

   /// You left voice.
   pub fn stop(&mut self, now: u64, cap: usize) {
      if self.tracked.take().is_none() {
         return;
      }
      self.flush(now, cap);
      self.starts.clear();
   }

   /// Someone else moved from `old` to `new`. True when the totals changed and
   /// want saving.
   pub fn moved(
      &mut self,
      user: u64,
      old: Option<u64>,
      new: Option<u64>,
      now: u64,
      cap: usize,
   ) -> bool {
      let Some(mine) = self.tracked else {
         return false;
      };
      if new == Some(mine) && old != Some(mine) {
         self.starts.insert(user, now);
         return false;
      }
      if old == Some(mine) && new != Some(mine) {
         let Some(start) = self.starts.remove(&user) else {
            return false;
         };
         *self.totals.entry(user).or_default() += now.saturating_sub(start) / 1000;
         self.trim(cap);
         return true;
      }
      false
   }

   /// Stored time plus the time running now.
   pub fn live(&self, user: u64, now: u64) -> u64 {
      let stored = self.totals.get(&user).copied().unwrap_or(0);
      let running = self
         .starts
         .get(&user)
         .map_or(0, |start| now.saturating_sub(*start) / 1000);
      stored + running
   }

   /// Drops the people with the least time once there are more than `cap`.
   pub fn trim(&mut self, cap: usize) {
      if self.totals.len() <= cap {
         return;
      }
      let mut rows: Vec<(u64, u64)> = self
         .totals
         .iter()
         .map(|(&user, &secs)| (secs, user))
         .collect();
      rows.sort_unstable();
      for (_, user) in rows.into_iter().take(self.totals.len() - cap) {
         self.totals.remove(&user);
      }
   }

   /// The totals as the `{"id": seconds}` object VoiceStats stored.
   pub fn to_json(&self) -> String {
      let mut rows: Vec<(&u64, &u64)> = self.totals.iter().collect();
      rows.sort_unstable();
      let body: Vec<String> = rows
         .into_iter()
         .map(|(user, secs)| format!("\"{user}\":{secs}"))
         .collect();
      format!("{{{}}}", body.join(","))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn formats_like_the_original() {
      assert_eq!(format_duration(0), "0s");
      assert_eq!(format_duration(59), "59s");
      assert_eq!(format_duration(61), "1m 1s");
      assert_eq!(format_duration(3600), "1h 0m 0s");
      assert_eq!(format_duration(3723), "1h 2m 3s");
   }

   #[test]
   fn counts_time_together() {
      let mut stats = Stats::default();
      stats.start(9, &[1], 0);
      assert!(!stats.moved(2, None, Some(9), 1_000, 10));
      assert_eq!(stats.live(2, 4_500), 3);
      assert!(stats.moved(2, Some(9), None, 6_000, 10));
      assert_eq!(stats.totals[&2], 5);
      assert!(!stats.moved(3, None, Some(8), 6_000, 10));
      stats.flush(10_500, 10);
      assert_eq!(stats.totals[&1], 10);
      // The half second left over keeps counting.
      assert_eq!(stats.live(1, 11_000), 11);
      stats.stop(12_000, 10);
      assert_eq!(stats.totals[&1], 12);
      assert!(stats.starts.is_empty());
      assert!(!stats.moved(1, None, Some(9), 13_000, 10));
   }

   #[test]
   fn caps_and_saves() {
      let mut stats = Stats::default();
      for (user, secs) in [(1, 30), (2, 10), (3, 20)] {
         stats.totals.insert(user, secs);
      }
      stats.trim(2);
      assert_eq!(stats.to_json(), "{\"1\":30,\"3\":20}");
   }
}
