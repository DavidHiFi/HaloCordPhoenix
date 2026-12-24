//! Friendship ranks: which rank a friend has from how long you have been friends.

use std::collections::HashMap;

/// Friends remembered; Discord allows 1000, this leaves room.
pub const MOST_FRIENDS: usize = 5000;

pub struct Rank {
   pub title:       &'static str,
   pub description: &'static str,
   /// Days of friendship it starts at.
   pub requirement: f64,
   pub emoji:       &'static str,
   /// 0xAARRGGBB for the mark beside names.
   pub color:       u32,
}

/// The original's seven ranks, word for word.
pub const RANKS: [Rank; 7] = [
   Rank { title: "Sprout", description: "Your friendship is just starting", requirement: 0.0, emoji: "🌱", color: 0xFF57_F287 },
   Rank {
      title:       "Blooming",
      description: "Your friendship is getting there! (1 Month)",
      requirement: 30.0,
      emoji:       "🌸",
      color:       0xFFEB_459E,
   },
   Rank {
      title:       "Burning",
      description: "Your friendship has reached terminal velocity (3 Months)",
      requirement: 90.0,
      emoji:       "🔥",
      color:       0xFFF5_7731,
   },
   Rank {
      title:       "Fighter",
      description: "Your friendship is strong (6 Months)",
      requirement: 182.5,
      emoji:       "🥊",
      color:       0xFFED_4245,
   },
   Rank {
      title:       "Star",
      description: "Your friendship has been going on for a WHILE (1 Year)",
      requirement: 365.0,
      emoji:       "⭐",
      color:       0xFFFE_E75C,
   },
   Rank {
      title:       "Royal",
      description: "Your friendship has gone through thick and thin- a whole 2 years!",
      requirement: 730.0,
      emoji:       "👑",
      color:       0xFF9B_59B6,
   },
   Rank {
      title:       "Besties",
      description: "How do you even manage this??? (5 Years)",
      requirement: 1826.25,
      emoji:       "💞",
      color:       0xFF58_65F2,
   },
];

fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
   era * 146_097 + of_cycle - 719_468
}

/// Seconds since 1970 from an ISO 8601 time like `2026-12-18T10:00:00.123+00:00` or `...Z`.
pub fn unix(text: &str) -> Option<i64> {
   let text = text.trim();
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   let rest = text.get(19..)?;
   let zone = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
   let offset = match zone {
      "" | "Z" | "z" => 0,
      _ => {
         let sign = match zone.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
         };
         let hours: i64 = zone.get(1..3)?.parse().ok()?;
         let minutes: i64 = zone.get(4..6).or_else(|| zone.get(3..5)).unwrap_or("0").parse().ok()?;
         sign * (hours * 3600 + minutes * 60)
      },
   };
   Some(days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// Whole days between `since` and `now`, both in seconds, like the original's `daysSince`.
pub fn days_since(since: i64, now: i64) -> i64 {
   (now - since).div_euclid(86_400)
}

/// The rank for that many days. The original compares with `>` on both ends, which leaves the
/// first day and each exact boundary day with no badge; this counts a boundary day as reached.
pub fn rank(days: i64) -> &'static Rank {
   let days = days.max(0) as f64;
   RANKS.iter().rev().find(|r| days >= r.requirement).unwrap_or(&RANKS[0])
}

/// The words shown when the rank is opened: the original's modal, as text.
pub fn card(rank: &Rank, days: i64) -> String {
   let unit = if days == 1 { "day" } else { "days" };
   format!("{} {}\n{}\nFriends for {days} {unit}.", rank.emoji, rank.title, rank.description)
}

/// Friends and when the friendship started, in seconds.
#[derive(Default)]
pub struct Friends {
   since: HashMap<u64, i64>,
}

impl Friends {
   pub fn clear(&mut self) {
      self.since.clear();
   }

   /// A relationship as Discord sends it: type 1 is a friend, anything else is not.
   pub fn note(&mut self, user: u64, kind: i64, since: Option<i64>) {
      if kind != 1 {
         self.since.remove(&user);
         return;
      }
      let Some(since) = since else { return };
      if self.since.len() >= MOST_FRIENDS && !self.since.contains_key(&user) {
         return;
      }
      self.since.insert(user, since);
   }

   pub fn forget(&mut self, user: u64) {
      self.since.remove(&user);
   }

   pub fn since(&self, user: u64) -> Option<i64> {
      self.since.get(&user).copied()
   }

   #[cfg_attr(not(test), allow(dead_code))]
   pub fn len(&self) -> usize {
      self.since.len()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const DAY: i64 = 86_400;

   #[test]
   fn ranks_by_days() {
      assert_eq!(rank(0).title, "Sprout");
      assert_eq!(rank(29).title, "Sprout");
      assert_eq!(rank(30).title, "Blooming");
      assert_eq!(rank(182).title, "Burning");
      assert_eq!(rank(183).title, "Fighter");
      assert_eq!(rank(1826).title, "Royal");
      assert_eq!(rank(1827).title, "Besties");
      assert_eq!(rank(-3).title, "Sprout");
   }

   #[test]
   fn counts_whole_days() {
      assert_eq!(days_since(1_000, 1_000 + DAY - 1), 0);
      assert_eq!(days_since(1_000, 1_000 + 365 * DAY), 365);
      assert_eq!(card(&RANKS[4], 400), "⭐ Star\nYour friendship has been going on for a WHILE (1 Year)\nFriends for 400 days.");
      assert!(card(&RANKS[0], 1).ends_with("1 day."));
      assert_eq!(unix("2021-03-01T12:00:00.123000+00:00"), Some(1_614_600_000));
   }

   #[test]
   fn keeps_only_friends_and_caps() {
      let mut f = Friends::default();
      f.note(1, 1, Some(10));
      f.note(2, 2, Some(10));
      f.note(3, 1, None);
      assert_eq!((f.since(1), f.since(2), f.since(3)), (Some(10), None, None));
      f.note(1, 2, None);
      assert_eq!(f.since(1), None);
      for user in 0..(MOST_FRIENDS as u64 + 10) {
         f.note(user + 100, 1, Some(0));
      }
      assert_eq!(f.len(), MOST_FRIENDS);
      f.forget(100);
      assert_eq!(f.since(100), None);
   }
}
