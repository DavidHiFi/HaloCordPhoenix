//! Dates, the month grid, notes and reminders, with no Sunbird calls, so it tests on the host.

use std::fmt::Write as _;

/// A day as year, month (1 to 12) and day (1 to 31).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
   pub year:  i32,
   pub month: u32,
   pub day:   u32,
}

/// One note on a day, with an optional time in minutes after midnight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
   pub id:       u64,
   pub day:      Day,
   pub time:     Option<u32>,
   pub text:     String,
   /// Minutes before the time to remind, or none for no reminder.
   pub remind:   Option<u32>,
   pub reminded: bool,
}

/// Days since 1970-01-01 for `day` (Howard Hinnant's civil calendar method).
#[must_use]
pub fn days_from(day: Day) -> i64 {
   let year = i64::from(day.year) - i64::from(day.month <= 2);
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let month = i64::from(day.month);
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day.day) - 1;
   let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
   era * 146_097 + of_cycle - 719_468
}

/// The day `days` after 1970-01-01.
#[must_use]
pub fn day_at(days: i64) -> Day {
   let days = days + 719_468;
   let era = days.div_euclid(146_097);
   let of_era = days - era * 146_097;
   let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
   let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let shifted = (5 * of_year + 2) / 153;
   let day = of_year - (153 * shifted + 2) / 5 + 1;
   let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
   let year = year_of_era + era * 400 + i64::from(month <= 2);
   Day {
      year:  i32::try_from(year).unwrap_or(1970),
      month: u32::try_from(month).unwrap_or(1),
      day:   u32::try_from(day).unwrap_or(1),
   }
}

/// The local day at `now_ms`, with the device `offset` in seconds east of UTC.
#[must_use]
pub fn today(now_ms: u64, offset: i32) -> Day {
   let seconds = i64::try_from(now_ms / 1000).unwrap_or(0) + i64::from(offset);
   day_at(seconds.div_euclid(86_400))
}

/// 0 for Monday through 6 for Sunday.
#[must_use]
pub fn weekday(day: Day) -> u32 {
   u32::try_from((days_from(day) + 3).rem_euclid(7)).unwrap_or(0)
}

#[must_use]
pub fn month_length(year: i32, month: u32) -> u32 {
   match month {
      2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
      2 => 28,
      4 | 6 | 9 | 11 => 30,
      _ => 31,
   }
}

/// The month `by` months after `year`/`month`.
#[must_use]
pub fn shift(year: i32, month: u32, by: i32) -> (i32, u32) {
   let index = i64::from(year) * 12 + i64::from(month) - 1 + i64::from(by);
   (i32::try_from(index.div_euclid(12)).unwrap_or(year), u32::try_from(index.rem_euclid(12) + 1).unwrap_or(1))
}

/// The month's grid, week by week: each week's ISO number and its seven days, none outside the
/// month.
#[must_use]
pub fn grid(year: i32, month: u32, monday_first: bool) -> Vec<(u32, [Option<u32>; 7])> {
   let first = Day {
      year,
      month,
      day: 1,
   };
   let lead = if monday_first { weekday(first) } else { (weekday(first) + 1) % 7 };
   let length = month_length(year, month);
   let mut weeks = Vec::new();
   let mut date = 1_i64 - i64::from(lead);
   while date <= i64::from(length) {
      let mut cells = [None; 7];
      for (at, cell) in cells.iter_mut().enumerate() {
         let value = date + i64::try_from(at).unwrap_or(0);
         if (1..=i64::from(length)).contains(&value) {
            *cell = u32::try_from(value).ok();
         }
      }
      // A week's Thursday names its ISO week, counted from Monday.
      let monday = date + if monday_first { 0 } else { 1 };
      let thursday = days_from(first) + monday - 1 + 3;
      weeks.push((iso_week(day_at(thursday)), cells));
      date += 7;
   }
   weeks
}

/// The ISO week number of `day`.
#[must_use]
pub fn iso_week(day: Day) -> u32 {
   let thursday = days_from(day) - i64::from(weekday(day)) + 3;
   let year = day_at(thursday).year;
   let start = days_from(Day {
      year,
      month: 1,
      day: 1,
   });
   u32::try_from((thursday - start) / 7 + 1).unwrap_or(1)
}

/// `HH:MM`, `H:MM`, `9am` or `2:30pm` as minutes after midnight.
#[must_use]
pub fn clock(text: &str) -> Option<u32> {
   let lower = text.trim().to_ascii_lowercase();
   let (body, half) = if let Some(rest) = lower.strip_suffix("am") {
      (rest, Some(false))
   } else if let Some(rest) = lower.strip_suffix("pm") {
      (rest, Some(true))
   } else {
      (lower.as_str(), None)
   };
   let (hour, minute) = body.split_once(':').unwrap_or((body, "0"));
   let mut hour: u32 = hour.trim().parse().ok()?;
   let minute: u32 = minute.trim().parse().ok()?;
   if minute > 59 {
      return None;
   }
   if let Some(pm) = half {
      if !(1..=12).contains(&hour) {
         return None;
      }
      hour = hour % 12 + if pm { 12 } else { 0 };
   }
   (hour < 24).then_some(hour * 60 + minute)
}

/// A typed note split into its time, when it starts with one, and its text.
#[must_use]
pub fn split_note(text: &str) -> (Option<u32>, String) {
   let text = text.trim();
   if let Some((first, rest)) = text.split_once(char::is_whitespace)
      && let Some(time) = clock(first)
   {
      return (Some(time), rest.trim().to_owned());
   }
   (None, text.to_owned())
}

#[must_use]
pub fn show_time(minutes: u32, twenty_four: bool) -> String {
   let (hour, minute) = (minutes / 60, minutes % 60);
   if twenty_four {
      return format!("{hour:02}:{minute:02}");
   }
   let half = if hour < 12 { "am" } else { "pm" };
   let shown = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{shown}:{minute:02}{half}")
}

/// Unix seconds of `minutes` after local midnight on `day`, with `offset` seconds east of UTC.
#[must_use]
pub fn unix(day: Day, minutes: u32, offset: i32) -> i64 {
   days_from(day) * 86_400 + i64::from(minutes) * 60 - i64::from(offset)
}

/// Whether the reminder for `note` is due at `now` unix seconds.
#[must_use]
pub fn due(note: &Note, now: i64, offset: i32) -> bool {
   let (Some(time), Some(before)) = (note.time, note.remind) else {
      return false;
   };
   let at = unix(note.day, time, offset);
   // Reminders more than a day late stay quiet, so an old calendar does not flood in.
   !note.reminded && now >= at - i64::from(before) * 60 && now < at + 86_400
}

fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         letter if u32::from(letter) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(letter));
         }
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

#[must_use]
pub fn date_text(day: Day) -> String {
   format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

#[must_use]
pub fn parse_date(text: &str) -> Option<Day> {
   let mut parts = text.trim().splitn(3, '-');
   let year = parts.next()?.parse().ok()?;
   let month = parts.next()?.parse().ok()?;
   let day = parts.next()?.parse().ok()?;
   ((1..=12).contains(&month) && (1..=month_length(year, month)).contains(&day)).then_some(Day {
      year,
      month,
      day,
   })
}

/// The notes as the JSON list storage keeps.
#[must_use]
pub fn save(notes: &[Note]) -> String {
   let rows: Vec<String> = notes
      .iter()
      .map(|note| {
         let time = note.time.map_or_else(|| "null".to_owned(), |time| time.to_string());
         let remind = note.remind.map_or_else(|| "null".to_owned(), |remind| remind.to_string());
         format!(
            "{{\"id\":{},\"date\":{},\"time\":{time},\"text\":{},\"remind\":{remind},\"reminded\":{}}}",
            quote(&note.id.to_string()),
            quote(&date_text(note.day)),
            quote(&note.text),
            note.reminded
         )
      })
      .collect();
   format!("[{}]", rows.join(","))
}

pub const MONTHS: [&str; 12] = [
   "January",
   "February",
   "March",
   "April",
   "May",
   "June",
   "July",
   "August",
   "September",
   "October",
   "November",
   "December",
];

#[cfg(test)]
mod tests {
   use super::*;

   fn day(year: i32, month: u32, day: u32) -> Day {
      Day {
         year,
         month,
         day,
      }
   }

   #[test]
   fn dates_round_trip() {
      assert_eq!(days_from(day(1970, 1, 1)), 0);
      assert_eq!(day_at(days_from(day(2026, 12, 11))), day(2026, 12, 11));
      assert_eq!(day_at(days_from(day(2000, 2, 29))), day(2000, 2, 29));
      assert_eq!(weekday(day(2026, 12, 11)), 4);
      assert_eq!(today(1_765_411_200_000, 36_000), day(2025, 12, 11));
      assert_eq!(shift(2026, 12, 1), (2027, 1));
      assert_eq!(shift(2026, 1, -1), (2025, 12));
   }

   #[test]
   fn month_grid() {
      // December 2026 starts on a Tuesday.
      let weeks = grid(2026, 12, true);
      assert_eq!(weeks[0].1, [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]);
      assert_eq!(weeks.len(), 5);
      assert_eq!(weeks[0].0, 49);
      let sunday = grid(2026, 12, false);
      assert_eq!(sunday[0].1[2], Some(1));
      assert_eq!(iso_week(day(2027, 1, 1)), 53);
   }

   #[test]
   fn reads_times_and_notes() {
      assert_eq!(clock("9:05"), Some(545));
      assert_eq!(clock("2:30pm"), Some(870));
      assert_eq!(clock("12am"), Some(0));
      assert_eq!(clock("25:00"), None);
      assert_eq!(split_note("14:00 Call mum"), (Some(840), "Call mum".to_owned()));
      assert_eq!(split_note("Bins out"), (None, "Bins out".to_owned()));
      assert_eq!(show_time(870, false), "2:30pm");
      assert_eq!(show_time(5, true), "00:05");
   }

   #[test]
   fn reminders_fire_once_in_time() {
      let note = Note {
         id:       1,
         day:      day(2026, 12, 11),
         time:     Some(600),
         text:     "x".to_owned(),
         remind:   Some(10),
         reminded: false,
      };
      let at = unix(note.day, 600, 0);
      assert!(!due(&note, at - 601, 0));
      assert!(due(&note, at - 600, 0));
      assert!(!due(&note, at + 90_000, 0));
      assert!(!due(&Note { reminded: true, ..note.clone() }, at, 0));
      assert!(!due(&Note { remind: None, ..note }, at, 0));
   }

   #[test]
   fn saves_and_reads_dates() {
      assert_eq!(parse_date("2026-02-29"), None);
      assert_eq!(parse_date("2028-02-29"), Some(day(2028, 2, 29)));
      let note = Note {
         id:       7,
         day:      day(2026, 1, 2),
         time:     None,
         text:     "a \"b\"".to_owned(),
         remind:   Some(5),
         reminded: false,
      };
      assert_eq!(
         save(&[note]),
         "[{\"id\":\"7\",\"date\":\"2026-01-02\",\"time\":null,\"text\":\"a \\\"b\\\"\",\"remind\":5,\"reminded\":false}]"
      );
   }
}
