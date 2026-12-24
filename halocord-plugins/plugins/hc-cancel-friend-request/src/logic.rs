//! Which people you have a friend request out to.

use std::collections::BTreeSet;

/// Discord's relationship type for a request you sent.
pub const OUTGOING: u64 = 4;
/// The most open requests kept. Discord caps pending requests well below this.
pub const MOST: usize = 5000;

/// The people you have sent a friend request to, kept from READY and relationship events.
#[derive(Debug, Default)]
pub struct Outgoing(BTreeSet<u64>);

impl Outgoing {
   /// Starts over from READY's list of `(person, type)`.
   pub fn reset(&mut self, all: impl IntoIterator<Item = (u64, u64)>) {
      self.0.clear();
      for (person, kind) in all {
         self.set(person, Some(kind));
      }
   }

   /// One person's relationship changed to `kind`, or went away when `None`.
   pub fn set(&mut self, person: u64, kind: Option<u64>) {
      if kind == Some(OUTGOING) {
         if self.0.len() < MOST {
            self.0.insert(person);
         }
      } else {
         self.0.remove(&person);
      }
   }

   pub fn has(&self, person: u64) -> bool {
      self.0.contains(&person)
   }

   #[cfg(test)]
   pub fn len(&self) -> usize {
      self.0.len()
   }
}

/// Where cancelling a request to `person` goes.
pub fn route(person: u64) -> String {
   format!("/users/@me/relationships/{person}")
}

/// Why Discord said no, in words.
pub fn refusal(status: u16) -> String {
   match status {
      401 | 403 => "Discord refused it".to_owned(),
      404 => "there is no request to cancel".to_owned(),
      429 => "Discord asked to slow down, try again in a moment".to_owned(),
      0 => "no answer from Discord".to_owned(),
      other => format!("Discord answered {other}"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tracks_requests() {
      let mut out = Outgoing::default();
      out.reset([(1, OUTGOING), (2, 1), (3, 3), (4, OUTGOING)]);
      assert!(out.has(1) && out.has(4) && !out.has(2) && !out.has(3));
      out.set(1, Some(1));
      assert!(!out.has(1));
      out.set(5, Some(OUTGOING));
      out.set(4, None);
      assert!(out.has(5) && !out.has(4));
      assert_eq!(out.len(), 1);
      out.reset([]);
      assert_eq!(out.len(), 0);
   }

   #[test]
   fn caps_the_list() {
      let mut out = Outgoing::default();
      out.reset((0..MOST as u64 + 10).map(|id| (id, OUTGOING)));
      assert_eq!(out.len(), MOST);
   }

   #[test]
   fn names_the_route_and_refusals() {
      assert_eq!(route(42), "/users/@me/relationships/42");
      assert_eq!(refusal(404), "there is no request to cancel");
      assert_eq!(refusal(500), "Discord answered 500");
   }
}
