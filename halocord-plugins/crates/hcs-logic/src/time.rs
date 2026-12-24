//! Calendar dates and clock times from Unix milliseconds, since plugins carry
//! no date crate.

pub const WEEKDAYS: [&str; 7] = [
   "Sunday",
   "Monday",
   "Tuesday",
   "Wednesday",
   "Thursday",
   "Friday",
   "Saturday",
];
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

/// One moment split into its calendar parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
   pub year:    i64,
   /// 1 to 12.
   pub month:   u32,
   /// 1 to 31.
   pub day:     u32,
   pub hour:    u32,
   pub minute:  u32,
   pub second:  u32,
   /// 0 is Sunday.
   pub weekday: usize,
}

/// Days since 1970-01-01 to a year, month and day, by Howard Hinnant's method.
#[must_use]
pub fn from_days(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
   let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
   let year = yoe + era * 400 + i64::from(month <= 2);
   (year, month, day)
}

/// A year, month and day to days since 1970-01-01.
#[must_use]
pub fn to_days(year: i64, month: u32, day: u32) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year.rem_euclid(400);
   let month = i64::from(month);
   let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// `ms` shifted by `offset` seconds, split into calendar parts.
#[must_use]
pub fn civil(ms: i64, offset: i32) -> Civil {
   let seconds = ms.div_euclid(1000) + i64::from(offset);
   let days = seconds.div_euclid(86_400);
   let rest = seconds.rem_euclid(86_400);
   let (year, month, day) = from_days(days);
   Civil {
      year,
      month,
      day,
      hour: (rest / 3600) as u32,
      minute: (rest % 3600 / 60) as u32,
      second: (rest % 60) as u32,
      weekday: (days + 4).rem_euclid(7) as usize,
   }
}

/// "6:05 PM", or "18:05" on a 24 hour clock.
#[must_use]
pub fn clock(time: &Civil, h24: bool) -> String {
   if h24 {
      return format!("{:02}:{:02}", time.hour, time.minute);
   }
   let half = if time.hour < 12 { "AM" } else { "PM" };
   let hour = match time.hour % 12 {
      0 => 12,
      hour => hour,
   };
   format!("{hour}:{:02} {half}", time.minute)
}

/// Discord's long timestamp, "Friday, 11 December 2026 6:05 PM".
#[must_use]
pub fn long(ms: i64, offset: i32, h24: bool) -> String {
   let time = civil(ms, offset);
   format!(
      "{}, {} {} {} {}",
      WEEKDAYS[time.weekday],
      time.day,
      MONTHS[time.month as usize - 1],
      time.year,
      clock(&time, h24)
   )
}

/// "11 December 2026".
#[must_use]
pub fn date(ms: i64, offset: i32) -> String {
   let time = civil(ms, offset);
   format!(
      "{} {} {}",
      time.day,
      MONTHS[time.month as usize - 1],
      time.year
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   const DEC_11_10AM: i64 = 1_796_983_200_000;

   #[test]
   fn splits_a_moment() {
      let time = civil(DEC_11_10AM, 0);
      assert_eq!(
         (time.year, time.month, time.day, time.hour),
         (2026, 12, 11, 10)
      );
      assert_eq!(WEEKDAYS[time.weekday], "Friday");
      assert_eq!(civil(DEC_11_10AM, 36_000).hour, 20);
      assert_eq!(civil(DEC_11_10AM, -39_600).day, 10);
   }

   #[test]
   fn days_round_trip() {
      for days in [-800_000, -1, 0, 59, 60, 11_016, 20_798, 400_000] {
         let (year, month, day) = from_days(days);
         assert_eq!(to_days(year, month, day), days);
      }
      assert_eq!(to_days(2000, 3, 1), 11_017);
   }

   #[test]
   fn formats() {
      assert_eq!(
         long(DEC_11_10AM, 0, false),
         "Friday, 11 December 2026 10:00 AM"
      );
      let later = DEC_11_10AM + 8 * 3_600_000 + 5 * 60_000;
      assert_eq!(long(later, 0, true), "Friday, 11 December 2026 18:05");
      assert_eq!(clock(&civil(0, 0), false), "12:00 AM");
      assert_eq!(date(0, 0), "1 January 1970");
   }
}
