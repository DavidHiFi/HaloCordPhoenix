//! Who is in which voice channel, with no Sunbird calls, so it tests on the host.

use std::collections::HashMap;

/// The user IDs in `text`, whatever separates them.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   let mut found: Vec<u64> = text
      .split(|c: char| !c.is_ascii_digit())
      .filter(|part| part.len() >= 15)
      .filter_map(|part| part.parse().ok())
      .collect();
   found.sort_unstable();
   found.dedup();
   found
}

/// The voice channel each watched person was last seen in.
#[derive(Default)]
pub struct Roster {
   seen: HashMap<u64, u64>,
}

impl Roster {
   /// Remembers that `user` is in `channel` already.
   pub fn mark(&mut self, user: u64, channel: u64) {
      self.seen.insert(user, channel);
   }

   /// Records where `user` is now and says whether that is a different place. Muting or turning a
   /// camera on sends the same channel again, which is not a move.
   pub fn moved(&mut self, user: u64, channel: Option<u64>) -> bool {
      let before = match channel {
         Some(channel) => self.seen.insert(user, channel),
         None => self.seen.remove(&user),
      };
      before != channel
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_ids() {
      let text = "343383572805058560, 1008376700000000000\n343383572805058560 12 bob";
      assert_eq!(ids(text), [343_383_572_805_058_560, 1_008_376_700_000_000_000]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn only_a_change_of_channel_is_a_move() {
      let mut roster = Roster::default();
      assert!(roster.moved(1, Some(5)));
      assert!(!roster.moved(1, Some(5)));
      assert!(roster.moved(1, Some(6)));
      assert!(roster.moved(1, None));
      assert!(!roster.moved(1, None));
   }

   #[test]
   fn people_already_there_do_not_count() {
      let mut roster = Roster::default();
      roster.mark(1, 5);
      assert!(!roster.moved(1, Some(5)));
   }
}
