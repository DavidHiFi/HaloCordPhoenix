//! The friends to walk through, what each card says, and the tally at the end.

/// One friend from `/users/@me/relationships`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
   pub id:       u64,
   pub username: String,
   /// The display name, or the username when they have none.
   pub name:     String,
   /// When the friendship started, in unix milliseconds.
   pub since_ms: Option<u64>,
}

/// Sorts friends by display name, ignoring case, then by id so the order is stable.
pub fn sort(friends: &mut [Friend]) {
   friends.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
}

/// Unix time in milliseconds for an ISO-8601 UTC stamp like
/// `2026-12-13T04:05:06Z`. None for anything else.
#[must_use]
pub fn epoch_ms(stamp: &str) -> Option<u64> {
   let bytes = stamp.as_bytes();
   if bytes.len() < 19 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || bytes.get(10) != Some(&b'T') {
      return None;
   }
   let num = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
   let (year, month, day, hour, minute, second) =
      (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   let y = if month <= 2 { year - 1 } else { year };
   let era = if y >= 0 { y } else { y - 399 } / 400;
   let yoe = y - era * 400;
   let mp = if month > 2 { month - 3 } else { month + 9 };
   let doy = (153 * mp + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + doe - 719_468;
   let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
   u64::try_from(secs).ok().map(|secs| secs.saturating_mul(1_000))
}

/// The calendar date for unix milliseconds, as `YYYY-MM-DD`.
#[must_use]
pub fn date_text(ms: u64) -> String {
   let days = (ms / 86_400_000) as i64 + 719_468;
   let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
   let doe = (days - era * 146_097) as u64;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let y = yoe as i64 + era * 400;
   let doy = (doe - (365 * yoe + yoe / 4 - yoe / 100)) as i64;
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if month <= 2 { y + 1 } else { y };
   format!("{year:04}-{month:02}-{day:02}")
}

/// Whole days from `since_ms` to `now_ms`, never negative.
#[must_use]
pub fn days_between(since_ms: u64, now_ms: u64) -> usize {
   usize::try_from(now_ms.saturating_sub(since_ms) / 86_400_000).unwrap_or(usize::MAX)
}

/// What one friend's card says under their name.
#[must_use]
pub fn card(friend: &Friend, last_ms: Option<u64>, now_ms: u64) -> String {
   let mut lines = Vec::new();
   match friend.since_ms {
      Some(since) => lines.push(format!(
         "Friends since {} ({} ago)",
         date_text(since),
         plural(days_between(since, now_ms), "day")
      )),
      None => lines.push("Friends since an unknown date".to_owned()),
   }
   match last_ms {
      Some(last) => lines.push(format!("Last DM message on {}", date_text(last))),
      None => lines.push("No messages with this person in your DMs".to_owned()),
   }
   lines.join("\n")
}

/// `count` with `word`, plural when it is not one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

/// What one unfriend reply means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
   Unfriended,
   /// Rate limited: wait this many milliseconds and try again.
   Wait(u32),
   Failed,
}

/// Reads an unfriend reply. `retry_after` is Discord's seconds to wait on a 429.
/// A 404 means they were already not a friend, which counts as unfriended.
#[must_use]
pub fn answer(status: u16, retry_after: Option<f64>) -> Answer {
   match status {
      200..=299 | 404 => Answer::Unfriended,
      429 => Answer::Wait(wait_ms(retry_after.unwrap_or(1.0))),
      _ => Answer::Failed,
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

/// The pause between unfriends, from the setting, kept between 0 and 10 seconds.
#[must_use]
pub fn delay(ms: f64) -> u32 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let ms = ms.clamp(0.0, 10_000.0) as u32;
   ms
}

#[derive(Default)]
pub struct Tally {
   pub kept:      usize,
   pub unfriended: Vec<String>,
   pub failed:    Vec<String>,
}

impl Tally {
   #[must_use]
   pub fn summary(&self, stopped: bool) -> String {
      let mut text = format!(
         "Friend Pruner: kept {}, unfriended {}{}.",
         self.kept,
         self.unfriended.len(),
         if stopped { ", stopped early" } else { "" }
      );
      if !self.unfriended.is_empty() {
         text.push_str(&format!("\nUnfriended: {}", self.unfriended.join(", ")));
      }
      if !self.failed.is_empty() {
         text.push_str(&format!("\nCould not unfriend: {}", self.failed.join(", ")));
      }
      text
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Answer,
      Friend,
      Tally,
      answer,
      card,
      date_text,
      days_between,
      delay,
      epoch_ms,
      plural,
      sort,
   };

   fn friend(id: u64, username: &str, name: &str, since_ms: Option<u64>) -> Friend {
      Friend {
         id,
         username: username.to_owned(),
         name: name.to_owned(),
         since_ms,
      }
   }

   const DAY: u64 = 86_400_000;

   #[test]
   fn epochs_and_dates_round_trip() {
      assert_eq!(epoch_ms("1970-01-01T00:00:00Z"), Some(0));
      assert_eq!(epoch_ms("2026-12-13T00:00:00Z"), Some(1_797_120_000_000));
      assert_eq!(epoch_ms("2026-13-01T00:00:00Z"), None);
      assert_eq!(date_text(0), "1970-01-01");
      assert_eq!(date_text(1_797_120_000_000), "2026-12-13");
      assert_eq!(days_between(0, 2 * DAY + 5), 2);
      assert_eq!(days_between(9 * DAY, DAY), 0);
   }

   #[test]
   fn cards_say_what_the_original_said() {
      let known = friend(1, "ana", "Ana", Some(0));
      assert_eq!(
         card(&known, Some(DAY), 2 * DAY),
         "Friends since 1970-01-01 (2 days ago)\nLast DM message on 1970-01-02"
      );
      let unknown = friend(2, "zed", "Zed", None);
      assert_eq!(
         card(&unknown, None, 2 * DAY),
         "Friends since an unknown date\nNo messages with this person in your DMs"
      );
   }

   #[test]
   fn sorts_by_display_name() {
      let mut friends = vec![
         friend(2, "z", "zed", None),
         friend(1, "a", "Ana", None),
         friend(3, "b", "ana", None),
      ];
      sort(&mut friends);
      assert_eq!(friends.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 3, 2]);
   }

   #[test]
   fn reads_replies() {
      assert_eq!(answer(204, None), Answer::Unfriended);
      assert_eq!(answer(404, None), Answer::Unfriended);
      assert_eq!(answer(429, Some(2.5)), Answer::Wait(2600));
      assert_eq!(answer(403, None), Answer::Failed);
      assert_eq!(plural(1, "day"), "1 day");
      assert_eq!(plural(0, "day"), "0 days");
      assert_eq!(delay(-5.0), 0);
      assert_eq!(delay(99_999.0), 10_000);
   }

   #[test]
   fn tally_words() {
      let tally = Tally {
         kept: 2,
         unfriended: vec!["A".to_owned()],
         failed: Vec::new(),
      };
      assert_eq!(
         tally.summary(true),
         "Friend Pruner: kept 2, unfriended 1, stopped early.\nUnfriended: A"
      );
   }
}
