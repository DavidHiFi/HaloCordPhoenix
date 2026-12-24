//! When HopOn opens its link.

use std::collections::BTreeSet;

/// Most blocked people remembered.
pub const MOST_BLOCKED: usize = 10_000;
/// Discord's relationship type for someone you blocked.
pub const BLOCKED: u64 = 2;

/// People you blocked, capped at `MOST_BLOCKED`.
#[derive(Debug, Default)]
pub struct Blocked(BTreeSet<u64>);

impl Blocked {
   pub fn reset(&mut self, entries: impl IntoIterator<Item = (u64, u64)>) {
      self.0.clear();
      for (person, kind) in entries {
         self.set(person, Some(kind));
      }
   }

   pub fn set(&mut self, person: u64, kind: Option<u64>) {
      if kind == Some(BLOCKED) {
         if self.0.len() < MOST_BLOCKED {
            self.0.insert(person);
         }
      } else {
         self.0.remove(&person);
      }
   }

   pub fn has(&self, person: u64) -> bool {
      self.0.contains(&person)
   }
}

/// One new message, as far as the rules care.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
   pub channel: u64,
   pub open:    Option<u64>,
   pub blocked: bool,
   pub mine:    bool,
}

/// Whether to open the link: a message in the open channel from someone not blocked, outside
/// the cooldown, and not your own when those are skipped.
pub fn opens(seen: Seen, skip_mine: bool, last_ms: Option<u64>, now_ms: u64, cooldown_s: f64) -> bool {
   let wait = (cooldown_s.max(0.0) * 1000.0) as u64;
   seen.open == Some(seen.channel)
      && !seen.blocked
      && !(skip_mine && seen.mine)
      && last_ms.is_none_or(|last| now_ms.saturating_sub(last) >= wait)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn seen() -> Seen {
      Seen { channel: 5, open: Some(5), blocked: false, mine: false }
   }

   #[test]
   fn opens_only_in_the_open_channel() {
      assert!(opens(seen(), false, None, 0, 0.0));
      assert!(!opens(Seen { open: Some(6), ..seen() }, false, None, 0, 0.0));
      assert!(!opens(Seen { open: None, ..seen() }, false, None, 0, 0.0));
      assert!(!opens(Seen { blocked: true, ..seen() }, false, None, 0, 0.0));
      assert!(opens(Seen { mine: true, ..seen() }, false, None, 0, 0.0));
      assert!(!opens(Seen { mine: true, ..seen() }, true, None, 0, 0.0));
   }

   #[test]
   fn waits_out_the_cooldown() {
      assert!(!opens(seen(), false, Some(1_000), 5_000, 10.0));
      assert!(opens(seen(), false, Some(1_000), 11_000, 10.0));
      assert!(opens(seen(), false, Some(1_000), 1_000, 0.0));
   }

   #[test]
   fn tracks_blocked_people() {
      let mut blocked = Blocked::default();
      blocked.reset([(1, BLOCKED), (2, 1)]);
      assert!(blocked.has(1));
      assert!(!blocked.has(2));
      blocked.set(1, None);
      assert!(!blocked.has(1));
   }
}
