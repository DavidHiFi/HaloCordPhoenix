//! Discord's timestamps and how the time left reads.

/// `2026-11-30T10:00:00.000000+00:00` as Unix milliseconds. Discord sends UTC.
#[must_use]
pub fn unix_ms(stamp: &str) -> Option<u64> {
   let number = |from: usize, to: usize| stamp.get(from..to)?.parse::<u64>().ok();
   let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
   let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
   if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   let leap = |year: u64| year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
   let mut days = (1970..year).map(|year| if leap(year) { 366 } else { 365 }).sum::<u64>();
   let lengths = [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
   days += lengths.iter().take(usize::try_from(month).ok()? - 1).sum::<u64>() + day - 1;
   Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
}

/// The time left, its two largest parts: `1h 5m`.
#[must_use]
pub fn left(ms: u64) -> String {
   let total = ms.div_ceil(1000);
   let parts = [(total / 86_400, 'd'), (total % 86_400 / 3600, 'h'), (total % 3600 / 60, 'm'), (total % 60, 's')];
   let Some(first) = parts.iter().position(|(value, _)| *value > 0) else {
      return "0s".to_owned();
   };
   parts
      .iter()
      .skip(first)
      .take(2)
      .filter(|(value, _)| *value > 0)
      .map(|(value, unit)| format!("{value}{unit}"))
      .collect::<Vec<_>>()
      .join(" ")
}

/// How long until `left` reads differently, for `ms` left: a second under an hour, else until
/// just past the minute.
#[must_use]
pub const fn step(ms: u64) -> u64 {
   if ms <= 3_600_000 {
      1000
   } else {
      ms % 60_000 + 1000
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn stamps_are_read_as_utc() {
      assert_eq!(unix_ms("1970-01-02T00:00:01.000000+00:00"), Some(86_401_000));
      assert_eq!(unix_ms("2026-12-18T05:00:00.000000+00:00"), Some(1_797_570_000_000));
      assert_eq!(unix_ms("2024-03-01T00:00:00+00:00"), Some(1_709_251_200_000));
      assert_eq!(unix_ms("soon"), None);
      assert_eq!(unix_ms("2026-13-01T00:00:00+00:00"), None);
   }

   #[test]
   fn the_two_largest_parts_show() {
      assert_eq!(left(0), "0s");
      assert_eq!(left(1), "1s");
      assert_eq!(left(65_000), "1m 5s");
      assert_eq!(left(3_600_000), "1h");
      assert_eq!(left(3_900_000), "1h 5m");
      assert_eq!(left(86_400_000 + 5000), "1d");
   }

   #[test]
   fn it_redraws_only_when_the_words_change() {
      assert_eq!(step(59_000), 1000);
      assert_eq!(step(3_600_000), 1000);
      assert_eq!(step(7_230_000), 31_000);
      assert_ne!(left(7_230_000), left(7_230_000 - step(7_230_000)));
   }
}
