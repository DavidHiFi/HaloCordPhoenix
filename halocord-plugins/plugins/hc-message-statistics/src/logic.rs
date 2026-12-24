//! Counts the messages you send per local day and sums them up.

use std::collections::BTreeMap;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// How many days of counts are kept.
pub const KEEP_DAYS: i64 = 365;

/// The storage key for one day's count.
#[must_use]
pub fn key(day: i64) -> String {
   format!("d{day}")
}

/// The day a storage key holds, if it is one of ours.
#[must_use]
pub fn day_of_key(key: &str) -> Option<i64> {
   key.strip_prefix('d')?.parse().ok()
}

/// The local day number of `now` ms, with the device `offset` in seconds east of UTC.
#[must_use]
pub fn day(now: u64, offset: i32) -> i64 {
   let local = i64::try_from(now).unwrap_or(i64::MAX - DAY_MS) + i64::from(offset) * 1000;
   local.div_euclid(DAY_MS)
}

/// Every count, worked out for one day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
   pub today:   u64,
   pub week:    u64,
   pub month:   u64,
   pub year:    u64,
   pub total:   u64,
   pub average: u64,
   pub best:    u64,
   pub streak:  u64,
}

fn since(days: &BTreeMap<i64, u64>, today: i64, span: i64) -> u64 {
   days.range(today - span + 1..=today).map(|(_, count)| count).sum()
}

/// Days in a row that met `goal`, ending today, or yesterday while today is still going.
#[must_use]
pub fn streak(days: &BTreeMap<i64, u64>, today: i64, goal: u64) -> u64 {
   let hit = |day: i64| days.get(&day).copied().unwrap_or(0) >= goal.max(1);
   let mut day = if hit(today) { today } else { today - 1 };
   let mut count = 0;
   while hit(day) && count < 400 {
      count += 1;
      day -= 1;
   }
   count
}

/// Sums the counts in `days` as seen on `today`.
#[must_use]
pub fn summary(days: &BTreeMap<i64, u64>, today: i64, goal: u64) -> Summary {
   let kept = days.range(today - KEEP_DAYS + 1..=today);
   let total: u64 = kept.clone().map(|(_, count)| count).sum();
   let first = kept.clone().next().map_or(today, |(day, _)| *day);
   let span = u64::try_from(today - first + 1).unwrap_or(1).max(1);
   Summary {
      today: days.get(&today).copied().unwrap_or(0),
      week: since(days, today, 7),
      month: since(days, today, 30),
      year: since(days, today, KEEP_DAYS),
      total,
      average: (total + span / 2) / span,
      best: kept.map(|(_, count)| *count).max().unwrap_or(0),
      streak: streak(days, today, goal),
   }
}

/// The one-line reply, as the original sent it.
#[must_use]
pub fn line(sum: &Summary) -> String {
   format!(
      "📊 **Your messages** · today **{}** · week **{}** · month **{}** · year **{}** · all-time **{}**",
      sum.today, sum.week, sum.month, sum.year, sum.total
   )
}

/// The full panel as text, with the daily goal bar.
#[must_use]
pub fn panel(sum: &Summary, goal: u64) -> String {
   let goal = goal.max(1);
   let percent = (sum.today.saturating_mul(100) / goal).min(100);
   let filled = usize::try_from(percent / 10).unwrap_or(10);
   let bar = format!("{}{}", "█".repeat(filled), "░".repeat(10 - filled));
   format!(
      "🎯 **Daily goal** {goal} a day\n`{bar}` {percent}% · sent today {today} / {goal}\n\n📊 **Stats**\nToday: **{today}**\nThis week: **{week}**\nThis month: **{month}**\nThis year: **{year}**\nAll time (tracked): **{total}**\nDaily average: **{average}**\nBest day: **{best}**\nCurrent streak: **{streak}** day(s)",
      today = sum.today,
      week = sum.week,
      month = sum.month,
      year = sum.year,
      total = sum.total,
      average = sum.average,
      best = sum.best,
      streak = sum.streak,
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn days(list: &[(i64, u64)]) -> BTreeMap<i64, u64> {
      list.iter().copied().collect()
   }

   #[test]
   fn local_days() {
      assert_eq!(day(0, 0), 0);
      assert_eq!(day(86_400_000 - 1, 0), 0);
      assert_eq!(day(86_400_000 - 1, 3600), 1);
      assert_eq!(day(0, -3600), -1);
      assert_eq!(day_of_key(&key(20_432)), Some(20_432));
      assert_eq!(day_of_key("paused"), None);
   }

   #[test]
   fn sums() {
      let list = days(&[(100, 5), (99, 3), (94, 2), (93, 7), (71, 1), (70, 4), (-300, 9)]);
      let sum = summary(&list, 100, 3);
      assert_eq!((sum.today, sum.week, sum.month, sum.year, sum.total), (5, 10, 18, 22, 22));
      assert_eq!(sum.best, 7);
      assert_eq!(sum.average, 1);
      assert_eq!(sum.streak, 2);
   }

   #[test]
   fn streak_waits_for_today() {
      let list = days(&[(99, 3), (98, 3), (97, 1)]);
      assert_eq!(streak(&list, 100, 3), 2);
      assert_eq!(streak(&list, 101, 3), 0);
      assert_eq!(streak(&BTreeMap::new(), 100, 0), 0);
   }

   #[test]
   fn panel_bar() {
      let sum = Summary { today: 50, ..Summary::default() };
      assert!(panel(&sum, 100).contains("`█████░░░░░` 50%"));
      assert!(panel(&Summary { today: 500, ..sum }, 100).contains("100%"));
      assert!(line(&sum).contains("today **50**"));
   }
}
