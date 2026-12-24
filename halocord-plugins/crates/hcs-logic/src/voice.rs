//! Who sits where in voice, and what changed for them, fed from gateway voice
//! states so each voice plugin reads the same picture.

use std::collections::HashMap;

/// A server, or 0 for DM and group calls.
pub type Guild = u64;

/// One person's seat, as a voice state describes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seat {
   pub channel:   u64,
   /// Muted or deafened by a moderator.
   pub mute:      bool,
   pub deaf:      bool,
   pub self_mute: bool,
   pub self_deaf: bool,
   pub video:     bool,
   pub stream:    bool,
}

/// One thing that changed between two voice states of the same person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
   Join(u64),
   Leave(u64),
   Move { from: u64, to: u64 },
   ServerMute(bool),
   ServerDeafen(bool),
   SelfMute(bool),
   SelfDeafen(bool),
   Video(bool),
   Stream(bool),
}

/// What changed from `old` to `new`. A join or leave says nothing about flags.
#[must_use]
pub fn changes(old: Option<&Seat>, new: Option<&Seat>) -> Vec<Change> {
   match (old, new) {
      (None, None) => Vec::new(),
      (None, Some(new)) => vec![Change::Join(new.channel)],
      (Some(old), None) => vec![Change::Leave(old.channel)],
      (Some(old), Some(new)) => {
         let mut out = Vec::new();
         if old.channel != new.channel {
            out.push(Change::Move {
               from: old.channel,
               to:   new.channel,
            });
         }
         let flags = [
            (old.mute, new.mute, Change::ServerMute as fn(bool) -> Change),
            (old.deaf, new.deaf, Change::ServerDeafen),
            (old.self_mute, new.self_mute, Change::SelfMute),
            (old.self_deaf, new.self_deaf, Change::SelfDeafen),
            (old.video, new.video, Change::Video),
            (old.stream, new.stream, Change::Stream),
         ];
         for (was, now, change) in flags {
            if was != now {
               out.push(change(now));
            }
         }
         out
      },
   }
}

#[derive(Default)]
pub struct Seats {
   seats: HashMap<(Guild, u64), Seat>,
}

impl Seats {
   /// Puts `user` in `seat`, or out of voice with none, and returns the seat
   /// they had before.
   pub fn set(&mut self, guild: Guild, user: u64, seat: Option<Seat>) -> Option<Seat> {
      match seat {
         Some(seat) => self.seats.insert((guild, user), seat),
         None => self.seats.remove(&(guild, user)),
      }
   }

   /// Forgets every seat in `guild` and returns who sat where.
   pub fn clear_guild(&mut self, guild: Guild) -> Vec<(u64, Seat)> {
      let mut gone = Vec::new();
      self.seats.retain(|&(seat_guild, user), seat| {
         let keep = seat_guild != guild;
         if !keep {
            gone.push((user, *seat));
         }
         keep
      });
      gone
   }

   pub fn clear(&mut self) {
      self.seats.clear();
   }

   #[must_use]
   pub fn seat(&self, guild: Guild, user: u64) -> Option<&Seat> {
      self.seats.get(&(guild, user))
   }

   /// Where `user` sits in any server or call.
   #[must_use]
   pub fn find(&self, user: u64) -> Option<(Guild, Seat)> {
      self
         .seats
         .iter()
         .find(|((_, seat_user), _)| *seat_user == user)
         .map(|(&(guild, _), &seat)| (guild, seat))
   }

   /// Every seat, as server, person and seat, in no order.
   pub fn all(&self) -> impl Iterator<Item = (Guild, u64, Seat)> + '_ {
      self
         .seats
         .iter()
         .map(|(&(guild, user), &seat)| (guild, user, seat))
   }

   /// Everyone in `channel`, lowest id first so the order holds between calls.
   #[must_use]
   pub fn users(&self, channel: u64) -> Vec<u64> {
      let mut users: Vec<u64> = self
         .seats
         .iter()
         .filter(|(_, seat)| seat.channel == channel)
         .map(|(&(_, user), _)| user)
         .collect();
      users.sort_unstable();
      users.dedup();
      users
   }

   /// Everyone in `channel` with their seats, lowest id first.
   #[must_use]
   pub fn seats_in(&self, channel: u64) -> Vec<(u64, Seat)> {
      let mut seats: Vec<(u64, Seat)> = self
         .seats
         .iter()
         .filter(|(_, seat)| seat.channel == channel)
         .map(|(&(_, user), &seat)| (user, seat))
         .collect();
      seats.sort_unstable_by_key(|(user, _)| *user);
      seats
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn at(channel: u64) -> Seat {
      Seat {
         channel,
         ..Seat::default()
      }
   }

   #[test]
   fn tracks_seats() {
      let mut seats = Seats::default();
      assert_eq!(seats.set(1, 10, Some(at(100))), None);
      assert_eq!(seats.set(1, 11, Some(at(100))), None);
      assert_eq!(seats.set(1, 12, Some(at(200))), None);
      assert_eq!(seats.users(100), vec![10, 11]);
      assert_eq!(seats.set(1, 11, Some(at(200))), Some(at(100)));
      assert_eq!(seats.users(200), vec![11, 12]);
      assert_eq!(seats.find(12), Some((1, at(200))));
      assert_eq!(seats.set(1, 12, None), Some(at(200)));
      assert_eq!(seats.find(12), None);
      let gone = seats.clear_guild(1);
      assert_eq!(gone.len(), 2);
      assert!(seats.users(100).is_empty());
   }

   #[test]
   fn reports_changes() {
      assert_eq!(changes(None, Some(&at(5))), vec![Change::Join(5)]);
      assert_eq!(changes(Some(&at(5)), None), vec![Change::Leave(5)]);
      let old = at(5);
      let new = Seat {
         channel: 6,
         mute: true,
         video: true,
         ..Seat::default()
      };
      assert_eq!(changes(Some(&old), Some(&new)), vec![
         Change::Move { from: 5, to: 6 },
         Change::ServerMute(true),
         Change::Video(true),
      ]);
      assert!(changes(Some(&old), Some(&old)).is_empty());
   }
}
