//! Keeps track of who sits where in voice and picks who to bring along, with no Sunbird calls, so
//! it tests on the host.

use std::collections::{
   HashMap,
   HashSet,
};

/// Ids, one per line or split by commas or spaces. Anything after `#` on a line is a note.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   let mut seen = HashSet::new();
   text
      .lines()
      .map(|line| line.split('#').next().unwrap_or_default())
      .flat_map(|line| line.split(|letter: char| letter == ',' || letter.is_whitespace()))
      .filter_map(|part| part.trim().parse().ok())
      .filter(|id| seen.insert(*id))
      .collect()
}

/// Who sits in which voice channel, per server.
#[derive(Default)]
pub struct Seats {
   seats: HashMap<(u64, u64), u64>,
   /// (person, channel they were in) pairs already tried, so each is tried once from there.
   tried: HashSet<(u64, u64)>,
}

impl Seats {
   /// Sets `user`'s seat in `guild`; `None` means they left voice. Returns where they were.
   pub fn set(&mut self, guild: u64, user: u64, channel: Option<u64>) -> Option<u64> {
      match channel {
         Some(channel) => self.seats.insert((guild, user), channel),
         None => self.seats.remove(&(guild, user)),
      }
   }

   /// Forgets one server, before its full list arrives again.
   pub fn clear_guild(&mut self, guild: u64) {
      self.seats.retain(|&(at, _), _| at != guild);
   }

   pub fn clear(&mut self) {
      self.seats.clear();
      self.tried.clear();
   }

   /// The listed people in `guild` who sit in another channel than `channel` and have not been
   /// tried from where they sit. Marks each returned person as tried.
   pub fn take_to_bring(&mut self, guild: u64, channel: u64, people: &[u64]) -> Vec<u64> {
      let mut out = Vec::new();
      for &person in people {
         let Some(&from) = self.seats.get(&(guild, person)) else {
            continue;
         };
         if from != channel && self.tried.insert((person, from)) {
            out.push(person);
         }
      }
      out
   }

   /// Lets a person be tried again once they have moved on their own.
   pub fn moved(&mut self, user: u64) {
      self.tried.retain(|&(person, _)| person != user);
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_lists_with_notes() {
      assert_eq!(ids("1 # Sam\n2, 3\n1\nnope"), vec![1, 2, 3]);
   }

   #[test]
   fn brings_each_person_once_from_where_they_are() {
      let mut seats = Seats::default();
      seats.set(9, 1, Some(100));
      seats.set(9, 2, Some(200));
      seats.set(8, 3, Some(300));
      assert_eq!(seats.take_to_bring(9, 200, &[1, 2, 3, 4]), vec![1]);
      assert!(seats.take_to_bring(9, 200, &[1]).is_empty());
      seats.moved(1);
      assert_eq!(seats.take_to_bring(9, 200, &[1]), vec![1]);
   }

   #[test]
   fn leaving_and_clearing() {
      let mut seats = Seats::default();
      assert_eq!(seats.set(9, 1, Some(100)), None);
      assert_eq!(seats.set(9, 1, None), Some(100));
      seats.set(9, 2, Some(100));
      seats.clear_guild(9);
      assert!(seats.take_to_bring(9, 200, &[2]).is_empty());
   }
}
