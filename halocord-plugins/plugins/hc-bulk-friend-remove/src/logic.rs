//! Who the friend list shows, what a remove reply means and the words around them, with no
//! Sunbird calls, so it tests on the host.

/// One friend from `/users/@me/relationships`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
   pub id:       u64,
   pub username: String,
   /// The display name, or the username when they have none.
   pub name:     String,
}

impl Friend {
   /// The row text: display name, then `@username` when it differs.
   #[must_use]
   pub fn label(&self) -> String {
      if self.name.eq_ignore_ascii_case(&self.username) {
         format!("@{}", self.username)
      } else {
         format!("{}  @{}", self.name, self.username)
      }
   }
}

/// Sorts friends by display name, ignoring case, then by id so the order is stable.
pub fn sort(friends: &mut [Friend]) {
   friends.sort_by(|a, b| {
      a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id))
   });
}

/// The indexes of `friends` whose display name or username holds `query`, ignoring case.
/// An empty query shows everyone.
#[must_use]
pub fn shown(friends: &[Friend], query: &str) -> Vec<usize> {
   let query = query.trim().to_lowercase();
   friends
      .iter()
      .enumerate()
      .filter(|(_, friend)| {
         query.is_empty()
            || friend.name.to_lowercase().contains(&query)
            || friend.username.to_lowercase().contains(&query)
      })
      .map(|(at, _)| at)
      .collect()
}

/// Whether every shown friend is ticked. False when nobody is shown.
#[must_use]
pub fn all_ticked(shown: &[usize], ticked: &[bool]) -> bool {
   !shown.is_empty() && shown.iter().all(|&at| ticked.get(at).copied().unwrap_or(false))
}

/// What one remove reply means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
   Removed,
   /// Rate limited: wait this many milliseconds and try again.
   Wait(u32),
   Failed,
}

/// Reads a remove reply. `retry_after` is Discord's seconds to wait on a 429. A 404 means they
/// were already not a friend, which counts as removed.
#[must_use]
pub fn outcome(status: u16, retry_after: Option<f64>) -> Outcome {
   match status {
      200..=299 | 404 => Outcome::Removed,
      429 => Outcome::Wait(wait_ms(retry_after.unwrap_or(1.0))),
      _ => Outcome::Failed,
   }
}

/// Discord's `retry_after` seconds as milliseconds, plus a little slack, capped at a minute.
#[must_use]
pub fn wait_ms(seconds: f64) -> u32 {
   let ms = (seconds.max(0.0) * 1000.0 + 100.0).min(60_000.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
   let ms = ms as u32;
   ms
}

/// The pause between removes, from the setting, kept between 0 and 10 seconds.
#[must_use]
pub fn delay(ms: f64) -> u32 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let ms = ms.clamp(0.0, 10_000.0) as u32;
   ms
}

/// `count` with `word`, plural when it is not one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

/// The line over the list: how many friends, and how many are ticked.
#[must_use]
pub fn summary(total: usize, ticked: usize) -> String {
   if ticked == 0 {
      plural(total, "friend")
   } else {
      format!("{}, {ticked} ticked", plural(total, "friend"))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn friend(id: u64, username: &str, name: &str) -> Friend {
      Friend {
         id,
         username: username.to_owned(),
         name: name.to_owned(),
      }
   }

   #[test]
   fn search_matches_name_or_username() {
      let friends = [friend(1, "ana", "Ana B"), friend(2, "zed", "Zed"), friend(3, "bob", "Bobby")];
      assert_eq!(shown(&friends, ""), [0, 1, 2]);
      assert_eq!(shown(&friends, " BO "), [2]);
      assert_eq!(shown(&friends, "a"), [0]);
      assert!(shown(&friends, "q").is_empty());
   }

   #[test]
   fn sorts_by_display_name() {
      let mut friends = vec![friend(2, "z", "zed"), friend(1, "a", "Ana"), friend(3, "b", "ana")];
      sort(&mut friends);
      let ids: Vec<u64> = friends.iter().map(|f| f.id).collect();
      assert_eq!(ids, [1, 3, 2]);
   }

   #[test]
   fn all_ticked_needs_someone_shown() {
      assert!(!all_ticked(&[], &[true]));
      assert!(all_ticked(&[0, 2], &[true, false, true]));
      assert!(!all_ticked(&[0, 1], &[true, false]));
   }

   #[test]
   fn reads_replies() {
      assert_eq!(outcome(204, None), Outcome::Removed);
      assert_eq!(outcome(404, None), Outcome::Removed);
      assert_eq!(outcome(429, Some(2.5)), Outcome::Wait(2600));
      assert_eq!(outcome(429, Some(500.0)), Outcome::Wait(60_000));
      assert_eq!(outcome(403, None), Outcome::Failed);
   }

   #[test]
   fn words() {
      assert_eq!(summary(1, 0), "1 friend");
      assert_eq!(summary(5, 2), "5 friends, 2 ticked");
      assert_eq!(friend(1, "ana", "Ana").label(), "@ana");
      assert_eq!(friend(1, "ana", "Ana B").label(), "Ana B  @ana");
      assert_eq!(delay(-5.0), 0);
      assert_eq!(delay(99_999.0), 10_000);
   }
}
