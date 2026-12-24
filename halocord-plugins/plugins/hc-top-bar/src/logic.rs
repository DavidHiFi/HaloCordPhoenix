//! The clock, date and line Top Bar draws. Kept free of the SDK so it tests on the host.

const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] =
   ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// How the date is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
   /// `Dec 11, 2026`
   Short,
   /// `Fri 11 Dec`
   DayMonth,
   /// `Fri, Dec 11`
   MonthDay,
   /// `2026-12-11`
   Iso,
}

/// Seconds since the epoch at `ms`, moved by `offset` seconds into local time.
fn local(ms: u64, offset: i32) -> i64 {
   i64::try_from(ms / 1000).unwrap_or(0) + i64::from(offset)
}

/// The time of day, with or without seconds, in 24 or 12 hour time.
pub fn clock(ms: u64, offset: i32, twelve: bool, seconds: bool) -> String {
   let day = local(ms, offset).rem_euclid(86_400);
   let (hour, minute, second) = (day / 3600, day / 60 % 60, day % 60);
   let tail = if seconds { format!(":{second:02}") } else { String::new() };
   if !twelve {
      return format!("{hour:02}:{minute:02}{tail}");
   }
   let half = if hour < 12 { "AM" } else { "PM" };
   let hour = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{hour}:{minute:02}{tail} {half}")
}

/// Year, month (1 to 12) and day for a count of days since 1970-01-01.
fn civil(days: i64) -> (i64, usize, i64) {
   let days = days + 719_468;
   let era = days.div_euclid(146_097);
   let of_era = days.rem_euclid(146_097);
   let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
   let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let shifted = (5 * of_year + 2) / 153;
   let day = of_year - (153 * shifted + 2) / 5 + 1;
   let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
   let year = year_of_era + era * 400 + i64::from(month <= 2);
   (year, usize::try_from(month).unwrap_or(1), day)
}

pub fn date(ms: u64, offset: i32, style: DateStyle) -> String {
   let days = local(ms, offset).div_euclid(86_400);
   let weekday = WEEKDAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)];
   let (year, month, day) = civil(days);
   let name = MONTHS[month - 1];
   match style {
      DateStyle::Short => format!("{name} {day}, {year}"),
      DateStyle::DayMonth => format!("{weekday} {day} {name}"),
      DateStyle::MonthDay => format!("{weekday}, {name} {day}"),
      DateStyle::Iso => format!("{year}-{month:02}-{day:02}"),
   }
}

/// How long Discord took to answer, or nothing when it didn't.
pub fn ping(ms: Option<u64>) -> String {
   ms.map_or_else(String::new, |ms| format!("{ms}ms"))
}

/// The shown parts joined by `separator`, skipping empty ones.
pub fn join(parts: &[String], separator: &str) -> String {
   let separator = if separator.is_empty() { " " } else { separator };
   parts.iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(separator)
}

/// Milliseconds until the next whole second or minute at `ms`, so the clock ticks on time.
pub fn until_tick(ms: u64, seconds: bool) -> u32 {
   let step = if seconds { 1000 } else { 60_000 };
   u32::try_from(step - ms % step).unwrap_or(1000).max(50)
}

#[cfg(test)]
mod tests {
   use super::*;

   // 2026-12-11 21:34:05 UTC, a Friday.
   const AT: u64 = 1_797_024_845_000;

   #[test]
   fn tells_the_time() {
      assert_eq!(clock(AT, 0, false, true), "21:34:05");
      assert_eq!(clock(AT, 0, true, false), "9:34 PM");
      assert_eq!(clock(AT, 10 * 3600, false, false), "07:34");
      assert_eq!(clock(AT - 21 * 3_600_000, 0, true, true), "12:34:05 AM");
   }

   #[test]
   fn tells_the_date() {
      assert_eq!(date(AT, 0, DateStyle::Short), "Dec 11, 2026");
      assert_eq!(date(AT, 0, DateStyle::DayMonth), "Fri 11 Dec");
      assert_eq!(date(AT, 10 * 3600, DateStyle::MonthDay), "Sat, Dec 12");
      assert_eq!(date(AT, 0, DateStyle::Iso), "2026-12-11");
      assert_eq!(date(0, 0, DateStyle::Iso), "1970-01-01");
      assert_eq!(date(951_782_400_000, 0, DateStyle::DayMonth), "Tue 29 Feb");
   }

   #[test]
   fn joins_the_parts() {
      let parts = ["Fri 11 Dec".to_owned(), String::new(), ping(Some(84))];
      assert_eq!(join(&parts, " | "), "Fri 11 Dec | 84ms");
      assert_eq!(join(&parts, ""), "Fri 11 Dec 84ms");
      assert_eq!(ping(None), "");
   }

   #[test]
   fn ticks_on_time() {
      assert_eq!(until_tick(AT + 250, true), 750);
      assert_eq!(until_tick(AT, false), 55_000);
      assert_eq!(until_tick(AT + 999, true), 50);
   }
}
