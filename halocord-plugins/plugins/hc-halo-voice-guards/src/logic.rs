//! Voice state fix's clock, Auto camera off's rules and Fake detector's streaks, with no Sunbird
//! calls, so they test on the host.

use std::collections::{
   HashMap,
   HashSet,
};

/// How long the server's view of your mute or deafen must stay apart from yours before it is sent
/// again, and the least time between two sends (Yapfast's Voice state fix).
pub const APART_MS: u64 = 2_500;
pub const BETWEEN_FIXES_MS: u64 = 15_000;
/// How many checks in a row someone must be heard while muted or deafened before they're marked,
/// so a person who mutes mid-word isn't.
pub const STREAK: u8 = 2;

const ADMINISTRATOR: u64 = 1 << 3;
/// Manage Server, Channels, Roles, Messages, Threads or Events, Kick, Ban, Moderate, Mute,
/// Deafen or Move Members: what Yapfast's Auto camera off counted as a moderator.
const MODERATING: u64 = (1 << 1)
   | (1 << 2)
   | (1 << 4)
   | (1 << 5)
   | (1 << 13)
   | (1 << 22)
   | (1 << 23)
   | (1 << 24)
   | (1 << 28)
   | (1 << 33)
   | (1 << 34)
   | (1 << 40);

/// Whether a voice state fix is due. Keeps when the two views first went apart and when the last
/// fix was sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FixClock {
   apart_since: Option<u64>,
   last_fix:    Option<u64>,
}

impl FixClock {
   /// Takes one look at whether the views are `apart` at `now`; true when a fix should go out.
   pub fn look(&mut self, apart: bool, now: u64) -> bool {
      if !apart {
         self.apart_since = None;
         return false;
      }
      let since = *self.apart_since.get_or_insert(now);
      let rested = self.last_fix.is_none_or(|last| now.saturating_sub(last) >= BETWEEN_FIXES_MS);
      if now.saturating_sub(since) >= APART_MS && rested {
         self.last_fix = Some(now);
         self.apart_since = None;
         return true;
      }
      false
   }

   pub fn reset(&mut self) {
      self.apart_since = None;
   }
}

/// Who turns the camera off when they join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
   Owner,
   Admin,
   Moderator,
}

impl Rank {
   #[must_use]
   pub const fn word(self) -> &'static str {
      match self {
         Self::Owner => "the server's owner",
         Self::Admin => "an admin",
         Self::Moderator => "a moderator",
      }
   }
}

/// `user`'s rank on server `guild` (owned by `owner`), with `member_roles`, given each role's
/// permissions.
#[must_use]
pub fn rank(user: u64, guild: u64, owner: Option<u64>, member_roles: &[u64], roles: &HashMap<u64, u64>) -> Option<Rank> {
   if owner == Some(user) {
      return Some(Rank::Owner);
   }
   let everyone = roles.get(&guild).copied().unwrap_or(0);
   let permissions = member_roles.iter().filter_map(|id| roles.get(id)).fold(everyone, |all, role| all | role);
   if permissions & ADMINISTRATOR != 0 {
      Some(Rank::Admin)
   } else if permissions & MODERATING != 0 {
      Some(Rank::Moderator)
   } else {
      None
   }
}

/// Whether a rank turns the camera off under the switches.
#[must_use]
pub const fn counts(rank: Rank, owner: bool, admins: bool, moderators: bool) -> bool {
   match rank {
      Rank::Owner => owner,
      Rank::Admin => admins,
      Rank::Moderator => moderators,
   }
}

/// User ids in a list split by commas, spaces or new lines; anything else is skipped.
#[must_use]
pub fn ids(text: &str) -> HashSet<u64> {
   text.split(|ch: char| ch == ',' || ch.is_whitespace()).filter_map(|part| part.trim().parse().ok()).collect()
}

/// What Fake detector says about someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fake {
   Mute,
   Deafen,
}

impl Fake {
   #[must_use]
   pub const fn words(self) -> &'static str {
      match self {
         Self::Mute => "Faking mute",
         Self::Deafen => "Faking deafen",
      }
   }
}

/// Fake detector's memory for one call: each person's streak and who was already reported.
#[derive(Debug, Default)]
pub struct Detector {
   streaks: HashMap<u64, (Fake, u8)>,
   told:    HashSet<(u64, Fake)>,
}

impl Detector {
   /// One look at a person; the mark to report the first time it holds `STREAK` looks in a row.
   pub fn see(&mut self, user: u64, speaking: bool, muted: bool, deafened: bool) -> Option<Fake> {
      let fake = match (speaking, deafened, muted) {
         (true, true, _) => Fake::Deafen,
         (true, false, true) => Fake::Mute,
         _ => {
            self.streaks.remove(&user);
            return None;
         },
      };
      let streak = match self.streaks.get(&user) {
         Some((seen, count)) if *seen == fake => count.saturating_add(1),
         _ => 1,
      };
      self.streaks.insert(user, (fake, streak));
      (streak >= STREAK && self.told.insert((user, fake))).then_some(fake)
   }

   /// Forgets everything, for a new call.
   pub fn clear(&mut self) {
      self.streaks.clear();
      self.told.clear();
   }

   /// Forgets people no longer in the call, so they're reported again if they come back faking.
   pub fn keep_only(&mut self, here: &HashSet<u64>) {
      self.streaks.retain(|user, _| here.contains(user));
      self.told.retain(|(user, _)| here.contains(user));
   }
}

/// The cache's key for an id: 20 digits, zero-padded.
#[must_use]
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

/// Whether Sunbird's version names a build whose command runner runs commands inside Discord's
/// runtime (loader patch #12; its versions end in `-halo` or `-halo<n>`). Elsewhere a command that
/// starts a Discord task on its first poll can panic Phoenix.
#[must_use]
pub fn private_build(version: &str) -> bool {
   version.rsplit('-').next().is_some_and(|last| {
      last.strip_prefix("halo").is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn fix_waits_for_the_views_to_stay_apart() {
      let mut clock = FixClock::default();
      assert!(!clock.look(true, 1_000));
      assert!(!clock.look(true, 3_000));
      assert!(clock.look(true, 3_500));
      assert!(!clock.look(false, 4_000));
   }

   #[test]
   fn fix_at_most_every_fifteen_seconds() {
      let mut clock = FixClock::default();
      assert!(!clock.look(true, 0));
      assert!(clock.look(true, 2_500));
      assert!(!clock.look(true, 3_000));
      assert!(!clock.look(true, 10_000));
      assert!(clock.look(true, 17_500));
   }

   #[test]
   fn agreeing_resets_the_wait() {
      let mut clock = FixClock::default();
      assert!(!clock.look(true, 0));
      assert!(!clock.look(false, 2_000));
      assert!(!clock.look(true, 2_400));
      assert!(!clock.look(true, 4_000));
      assert!(clock.look(true, 4_900));
   }

   #[test]
   fn ranks() {
      let roles = HashMap::from([(1, 0), (10, ADMINISTRATOR), (11, 1 << 40), (12, 1 << 11)]);
      assert_eq!(rank(5, 1, Some(5), &[], &roles), Some(Rank::Owner));
      assert_eq!(rank(5, 1, None, &[10], &roles), Some(Rank::Admin));
      assert_eq!(rank(5, 1, None, &[11], &roles), Some(Rank::Moderator));
      assert_eq!(rank(5, 1, None, &[12], &roles), None);
      assert!(counts(Rank::Admin, false, true, false));
      assert!(!counts(Rank::Moderator, true, true, false));
   }

   #[test]
   fn id_lists() {
      assert_eq!(ids("1, 2,3\n4 x"), HashSet::from([1, 2, 3, 4]));
      assert!(ids("").is_empty());
   }

   #[test]
   fn detector_needs_a_streak_and_reports_once() {
      let mut detector = Detector::default();
      assert_eq!(detector.see(7, true, true, false), None);
      assert_eq!(detector.see(7, true, true, false), Some(Fake::Mute));
      assert_eq!(detector.see(7, true, true, false), None);
      assert_eq!(detector.see(8, true, true, true), None);
      assert_eq!(detector.see(8, true, true, true), Some(Fake::Deafen));
   }

   #[test]
   fn detector_drops_a_broken_streak() {
      let mut detector = Detector::default();
      assert_eq!(detector.see(7, true, true, false), None);
      assert_eq!(detector.see(7, false, true, false), None);
      assert_eq!(detector.see(7, true, true, false), None);
      assert_eq!(detector.see(7, true, false, false), None);
   }

   #[test]
   fn detector_forgets_people_who_left() {
      let mut detector = Detector::default();
      detector.see(7, true, true, false);
      assert_eq!(detector.see(7, true, true, false), Some(Fake::Mute));
      detector.keep_only(&HashSet::new());
      detector.see(7, true, true, false);
      assert_eq!(detector.see(7, true, true, false), Some(Fake::Mute));
   }

   #[test]
   fn private_build_only_for_patched_versions() {
      assert!(private_build("2026.12.10.1147-771cf46b-halo"));
      assert!(private_build("2026.12.10.0000-halo1"));
      assert!(!private_build("2026.12.10.1147-771cf46b9"));
      assert!(!private_build("0.8.1"));
      assert!(!private_build(""));
   }
}
