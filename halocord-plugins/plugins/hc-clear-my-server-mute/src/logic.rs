//! Decides when to lift your own server mute, with no Sunbird calls, so it tests on the host.

use std::collections::HashSet;

/// What lands on your own seat, as a voice state update carries it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seat {
   pub mute: bool,
   pub deaf: bool,
}

/// What the plugin may lift.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wants {
   pub mute: bool,
   pub deaf: bool,
}

/// Server ids, one per line or split by commas or spaces. Anything else is skipped.
#[must_use]
pub fn ids(text: &str) -> HashSet<u64> {
   text
      .split(|letter: char| letter == ',' || letter.is_whitespace())
      .filter_map(|part| part.trim().parse().ok())
      .collect()
}

/// The member edit that lifts what `wants` allows from `seat`, or `None` when nothing needs it.
#[must_use]
pub fn lift(seat: Seat, wants: Wants) -> Option<String> {
   let mut fields = Vec::new();
   if seat.mute && wants.mute {
      fields.push("\"mute\":false");
   }
   if seat.deaf && wants.deaf {
      fields.push("\"deaf\":false");
   }
   (!fields.is_empty()).then(|| format!("{{{}}}", fields.join(",")))
}

/// Remembers the last seat tried in each server, so one mute is tried once and a refusal is not
/// retried until the mute changes.
#[derive(Default)]
pub struct Tries {
   last: std::collections::HashMap<u64, Seat>,
}

impl Tries {
   /// Whether `seat` in `guild` is new since the last try.
   pub fn fresh(&mut self, guild: u64, seat: Seat) -> bool {
      if !seat.mute && !seat.deaf {
         self.last.remove(&guild);
         return false;
      }
      self.last.insert(guild, seat) != Some(seat)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lifts_only_what_is_on_and_wanted() {
      let both = Wants {
         mute: true,
         deaf: true,
      };
      let seat = Seat {
         mute: true,
         deaf: false,
      };
      assert_eq!(lift(seat, both).as_deref(), Some("{\"mute\":false}"));
      let deaf = Seat {
         mute: true,
         deaf: true,
      };
      assert_eq!(lift(deaf, both).as_deref(), Some("{\"mute\":false,\"deaf\":false}"));
      let mute_only = Wants {
         mute: true,
         deaf: false,
      };
      assert_eq!(lift(Seat { mute: false, deaf: true }, mute_only), None);
      assert_eq!(lift(Seat::default(), both), None);
   }

   #[test]
   fn one_try_per_mute() {
      let mut tries = Tries::default();
      let muted = Seat {
         mute: true,
         deaf: false,
      };
      assert!(tries.fresh(1, muted));
      assert!(!tries.fresh(1, muted));
      assert!(tries.fresh(2, muted));
      assert!(!tries.fresh(1, Seat::default()));
      assert!(tries.fresh(1, muted));
   }

   #[test]
   fn reads_server_lists() {
      assert_eq!(ids("1, 2\n3 x"), HashSet::from([1, 2, 3]));
      assert!(ids("").is_empty());
   }
}
