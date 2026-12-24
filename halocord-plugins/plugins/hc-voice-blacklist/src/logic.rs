use std::collections::HashMap;

/// One blacklisted person in one voice channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
   pub user:    u64,
   pub channel: u64,
}

/// The blacklist, kept as a plain list.
#[derive(Default)]
pub struct Blacklist {
   entries: Vec<Entry>,
}

impl Blacklist {
   #[must_use]
   pub fn entries(&self) -> &[Entry] {
      &self.entries
   }

   #[must_use]
   pub fn has(&self, user: u64, channel: u64) -> bool {
      self.entries.iter().any(|entry| entry.user == user && entry.channel == channel)
   }

   /// Adds the pair, or removes it when it is already there. True when added.
   pub fn toggle(&mut self, user: u64, channel: u64) -> bool {
      if self.has(user, channel) {
         self.entries.retain(|entry| !(entry.user == user && entry.channel == channel));
         false
      } else {
         self.entries.push(Entry { user, channel });
         true
      }
   }

   /// Blacklisted entries a set of live voice states falls under.
   #[must_use]
   pub fn matching(&self, states: &[(u64, u64, u64)]) -> Vec<(Entry, u64)> {
      // states are (user, guild, channel)
      self.entries
         .iter()
         .filter_map(|entry| {
            states
               .iter()
               .find(|(user, _, channel)| *user == entry.user && *channel == entry.channel)
               .map(|(_, guild, _)| (*entry, *guild))
         })
         .collect()
   }
}

/// Saves the list as `user,channel` lines.
#[must_use]
pub fn encode(list: &Blacklist) -> String {
   list.entries().iter().map(|entry| format!("{},{}", entry.user, entry.channel)).collect::<Vec<_>>().join("\n")
}

/// Reads a saved list back. Bad lines are skipped.
#[must_use]
pub fn decode(text: &str) -> Blacklist {
   let mut list = Blacklist::default();
   for line in text.lines() {
      let mut parts = line.trim().split(',');
      let (Some(user), Some(channel)) = (parts.next().and_then(|one| one.trim().parse().ok()), parts.next().and_then(|one| one.trim().parse().ok())) else {
         continue;
      };
      if !list.has(user, channel) {
         list.entries.push(Entry { user, channel });
      }
   }
   list
}

/// The member patch body for the switched-on actions. Empty when none are on.
#[must_use]
pub fn mute_body(mute: bool, deafen: bool) -> String {
   let mut fields = Vec::new();
   if mute {
      fields.push("\"mute\":true");
   }
   if deafen {
      fields.push("\"deaf\":true");
   }
   format!("{{{}}}", fields.join(","))
}

/// Who was acted on recently, so one join is not punished many times over.
#[derive(Default)]
pub struct Recently {
   seen: HashMap<(u64, u64), u64>,
}

impl Recently {
   /// True when this pair was already handled within `wait_ms`.
   pub fn handled(&mut self, user: u64, channel: u64, now_ms: u64, wait_ms: u64) -> bool {
      let key = (user, channel);
      let recent = self.seen.get(&key).is_some_and(|at| now_ms.saturating_sub(*at) < wait_ms);
      if !recent {
         self.seen.insert(key, now_ms);
      }
      recent
   }
}

/// The check interval in milliseconds, clamped away from a busy loop.
#[must_use]
pub fn interval_ms(value: f64) -> u32 {
   if value.is_finite() {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let ms = value.clamp(250.0, 5_000.0) as u32;
      ms
   } else {
      1_000
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Blacklist,
      Entry,
      Recently,
      decode,
      encode,
      interval_ms,
      mute_body,
   };

   #[test]
   fn toggle_adds_then_removes() {
      let mut list = Blacklist::default();
      assert!(list.toggle(7, 9));
      assert!(list.has(7, 9));
      assert!(!list.toggle(7, 9));
      assert!(!list.has(7, 9));
   }

   #[test]
   fn saved_list_round_trips() {
      let mut list = Blacklist::default();
      list.toggle(7, 9);
      list.toggle(8, 10);
      let back = decode(&encode(&list));
      assert_eq!(back.entries(), list.entries());
      assert!(decode("junk\n1,2\n,3\n4\n").entries() == [Entry { user: 1, channel: 2 }]);
   }

   #[test]
   fn patch_body_only_has_switched_on_fields() {
      assert_eq!(mute_body(true, false), "{\"mute\":true}");
      assert_eq!(mute_body(false, true), "{\"deaf\":true}");
      assert_eq!(mute_body(true, true), "{\"mute\":true,\"deaf\":true}");
      assert_eq!(mute_body(false, false), "{}");
   }

   #[test]
   fn matching_needs_user_and_channel() {
      let mut list = Blacklist::default();
      list.toggle(7, 9);
      let states = [(7_u64, 5_u64, 9_u64), (8, 5, 9), (7, 5, 4)];
      assert_eq!(list.matching(&states), [(Entry { user: 7, channel: 9 }, 5)]);
   }

   #[test]
   fn recent_guard_blocks_repeats() {
      let mut recent = Recently::default();
      assert!(!recent.handled(7, 9, 1_000, 5_000));
      assert!(recent.handled(7, 9, 2_000, 5_000));
      assert!(!recent.handled(7, 9, 9_000, 5_000));
   }

   #[test]
   fn interval_clamps() {
      assert_eq!(interval_ms(100.0), 250);
      assert_eq!(interval_ms(1_000.0), 1_000);
      assert_eq!(interval_ms(f64::NAN), 1_000);
   }
}
