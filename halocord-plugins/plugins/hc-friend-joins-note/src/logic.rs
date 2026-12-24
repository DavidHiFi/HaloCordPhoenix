//! Who sits where, and when a friend's seat change is worth a notice.

use std::collections::{
   HashMap,
   HashSet,
};

/// Seats by user. Until the first full list (READY) arrives, the first sighting of each person
/// only remembers them, so turning the plugin on mid-session doesn't call everyone "joined".
#[derive(Default)]
pub struct Seats {
   seats: HashMap<u64, u64>,
   seen:  HashSet<u64>,
   ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
   Joined(u64),
   Moved(u64),
}

impl Seats {
   /// Forgets everyone ahead of a full list.
   pub fn reset(&mut self) {
      self.seats.clear();
      self.seen.clear();
      self.ready = false;
   }

   /// Records a seat from a full list, never as news.
   pub fn seed(&mut self, user: u64, channel: Option<u64>) {
      self.seen.insert(user);
      match channel {
         Some(channel) => self.seats.insert(user, channel),
         None => self.seats.remove(&user),
      };
   }

   /// The full list is in: from now on a new face counts as a join.
   pub fn mark_ready(&mut self) {
      self.ready = true;
   }

   /// A live seat change, and what it means.
   pub fn update(&mut self, user: u64, channel: Option<u64>) -> Option<Change> {
      let first = self.seen.insert(user);
      let before = match channel {
         Some(channel) => self.seats.insert(user, channel),
         None => self.seats.remove(&user),
      };
      if first && !self.ready {
         return None;
      }
      match (before, channel) {
         (None, Some(now)) => Some(Change::Joined(now)),
         (Some(before), Some(now)) if before != now => Some(Change::Moved(now)),
         _ => None,
      }
   }

   #[must_use]
   pub fn seat(&self, user: u64) -> Option<u64> {
      self.seats.get(&user).copied()
   }
}

/// One notice per person per `gap_ms`, so a shaky connection doesn't flood the screen.
#[derive(Default)]
pub struct Cooldown {
   last: HashMap<u64, u64>,
}

impl Cooldown {
   pub fn allow(&mut self, user: u64, now_ms: u64, gap_ms: u64) -> bool {
      match self.last.get(&user) {
         Some(&last) if now_ms.saturating_sub(last) < gap_ms => false,
         _ => {
            self.last.insert(user, now_ms);
            true
         },
      }
   }
}

/// `joined General in My Server` style text.
#[must_use]
pub fn body(change: Change, channel: Option<&str>, server: Option<&str>) -> String {
   let verb = match change {
      Change::Joined(_) => "joined",
      Change::Moved(_) => "moved to",
   };
   let room = channel.map_or_else(|| "a voice channel".to_owned(), |name| name.to_owned());
   match server {
      Some(server) => format!("{verb} {room} in {server}"),
      None => format!("{verb} {room}"),
   }
}

#[must_use]
pub fn avatar_url(user: u64, hash: Option<&str>) -> String {
   match hash {
      Some(hash) if !hash.is_empty() => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=128"),
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn first_look_only_remembers() {
      let mut seats = Seats::default();
      assert_eq!(seats.update(1, Some(10)), None);
      assert_eq!(seats.update(1, Some(11)), Some(Change::Moved(11)));
      assert_eq!(seats.update(1, None), None);
      assert_eq!(seats.update(1, Some(10)), Some(Change::Joined(10)));
      assert_eq!(seats.update(2, Some(10)), None);
   }

   #[test]
   fn after_ready_new_faces_join() {
      let mut seats = Seats::default();
      seats.seed(1, Some(10));
      seats.mark_ready();
      assert_eq!(seats.update(1, Some(10)), None);
      assert_eq!(seats.update(2, Some(10)), Some(Change::Joined(10)));
      assert_eq!(seats.seat(2), Some(10));
      seats.reset();
      assert_eq!(seats.seat(2), None);
      assert_eq!(seats.update(2, Some(10)), None);
   }

   #[test]
   fn cooldown_and_text() {
      let mut gate = Cooldown::default();
      assert!(gate.allow(1, 1_000, 60_000));
      assert!(!gate.allow(1, 30_000, 60_000));
      assert!(gate.allow(2, 30_000, 60_000));
      assert!(gate.allow(1, 61_000, 60_000));
      assert_eq!(body(Change::Joined(1), Some("General"), Some("Home")), "joined General in Home");
      assert_eq!(body(Change::Moved(1), None, None), "moved to a voice channel");
      assert_eq!(avatar_url(1 << 22, None), "https://cdn.discordapp.com/embed/avatars/1.png");
   }
}
