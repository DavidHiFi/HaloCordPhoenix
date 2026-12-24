//! Typing Friends' list, kept apart so it tests without the host.

use std::collections::{
   HashMap,
   HashSet,
};

/// Discord shows typing for ten seconds after each start.
pub const TYPING_MS: u64 = 10_000;

#[derive(Default)]
pub struct Typing {
   friends: HashSet<u64>,
   /// Friend id to (where, until when), in the order they started.
   now:     Vec<(u64, String, u64)>,
   names:   HashMap<u64, String>,
}

impl Typing {
   pub fn befriend(&mut self, user: u64, name: Option<String>) {
      self.friends.insert(user);
      if let Some(name) = name {
         self.names.insert(user, name);
      }
   }

   pub fn unfriend(&mut self, user: u64) {
      self.friends.remove(&user);
      self.stop(user);
   }

   pub fn forget_friends(&mut self) {
      self.friends.clear();
      self.now.clear();
   }

   /// A typing start; true when the list changed.
   pub fn start(&mut self, user: u64, place: String, at: u64, name: Option<String>) -> bool {
      if !self.friends.contains(&user) {
         return false;
      }
      if let Some(name) = name {
         self.names.insert(user, name);
      }
      self.now.retain(|(who, ..)| *who != user);
      self.now.push((user, place, at + TYPING_MS));
      true
   }

   /// A message from `user` ends their typing; true when the list changed.
   pub fn stop(&mut self, user: u64) -> bool {
      let before = self.now.len();
      self.now.retain(|(who, ..)| *who != user);
      self.now.len() != before
   }

   /// Drops typing that ran out; true when the list changed.
   pub fn expire(&mut self, at: u64) -> bool {
      let before = self.now.len();
      self.now.retain(|(.., until)| *until > at);
      self.now.len() != before
   }

   pub fn any(&self) -> bool {
      !self.now.is_empty()
   }

   fn name(&self, user: u64) -> String {
      self.names.get(&user).cloned().unwrap_or_else(|| format!("Friend {user}"))
   }

   /// The panel's title and subtitle, or None when nobody types. Shows `most` names.
   pub fn panel(&self, most: usize) -> Option<(String, String)> {
      let count = self.now.len();
      if count == 0 {
         return None;
      }
      let title = if count == 1 {
         format!("{} is typing", self.name(self.now[0].0))
      } else {
         format!("{count} friends are typing")
      };
      let most = most.max(1);
      let mut lines: Vec<String> = self
         .now
         .iter()
         .take(most)
         .map(|(user, place, _)| format!("{} in {place}", self.name(*user)))
         .collect();
      if count > most {
         lines.push(format!("and {} more", count - most));
      }
      Some((title, lines.join("\n")))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_friends_count() {
      let mut typing = Typing::default();
      assert!(!typing.start(1, "a DM".into(), 0, None));
      typing.befriend(1, Some("Ada".into()));
      assert!(typing.start(1, "a DM".into(), 0, None));
      assert_eq!(typing.panel(3), Some(("Ada is typing".into(), "Ada in a DM".into())));
   }

   #[test]
   fn typing_runs_out_or_stops() {
      let mut typing = Typing::default();
      typing.befriend(1, None);
      typing.befriend(2, None);
      typing.start(1, "Server".into(), 0, None);
      typing.start(2, "Server".into(), 5000, None);
      assert!(typing.expire(TYPING_MS));
      assert!(typing.stop(2));
      assert!(!typing.any());
   }

   #[test]
   fn long_lists_are_cut() {
      let mut typing = Typing::default();
      for user in 1..=4 {
         typing.befriend(user, Some(format!("F{user}")));
         typing.start(user, "a DM".into(), 0, None);
      }
      let (title, body) = typing.panel(2).unwrap();
      assert_eq!(title, "4 friends are typing");
      assert_eq!(body, "F1 in a DM\nF2 in a DM\nand 2 more");
   }

   #[test]
   fn unfriend_clears() {
      let mut typing = Typing::default();
      typing.befriend(1, None);
      typing.start(1, "a DM".into(), 0, None);
      typing.unfriend(1);
      assert!(typing.panel(3).is_none());
      assert!(!typing.start(1, "a DM".into(), 0, None));
   }
}
