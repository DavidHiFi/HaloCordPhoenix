//! Which DMs already made their one sound, with no Sunbird calls, so it tests on the host.

use std::collections::HashSet;

/// Discord's `SUPPRESS_NOTIFICATIONS` message flag.
pub const SILENT: u64 = 1 << 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   User,
   Group,
}

/// Which kinds of DM the setting covers.
#[derive(Clone, Copy)]
pub struct Wants {
   pub users:  bool,
   pub groups: bool,
}

impl Wants {
   #[must_use]
   pub const fn covers(self, kind: Kind) -> bool {
      match kind {
         Kind::User => self.users,
         Kind::Group => self.groups,
      }
   }
}

/// The DMs with an unread message that has already made its sound.
#[derive(Default)]
pub struct Seen {
   unread: HashSet<u64>,
}

impl Seen {
   /// Whether this is the first unread message in `channel`, which it records.
   pub fn first(&mut self, channel: u64) -> bool {
      self.unread.insert(channel)
   }

   pub fn read(&mut self, channel: u64) {
      self.unread.remove(&channel);
   }
}

/// Whether `user` is in the setting's list of ids.
#[must_use]
pub fn listed(list: &str, user: u64) -> bool {
   list.split(|c: char| !c.is_ascii_digit()).any(|id| id.parse() == Ok(user))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn one_ping_until_read() {
      let mut seen = Seen::default();
      assert!(seen.first(1));
      assert!(!seen.first(1));
      assert!(seen.first(2));
      seen.read(1);
      assert!(seen.first(1));
   }

   #[test]
   fn covers_the_chosen_kind() {
      let wants = Wants {
         users:  true,
         groups: false,
      };
      assert!(wants.covers(Kind::User));
      assert!(!wants.covers(Kind::Group));
   }

   #[test]
   fn reads_the_id_list() {
      assert!(listed("12, 34", 34));
      assert!(!listed("12, 34", 3));
      assert!(!listed("", 0));
   }
}
