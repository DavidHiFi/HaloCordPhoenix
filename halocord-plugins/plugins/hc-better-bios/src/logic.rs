//! When someone joined a server and when their account was made, with no
//! Sunbird calls, so it tests on the host.

/// Discord's epoch, the first second of 2015, in milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

const MONTHS: [&str; 12] = [
   "January", "February", "March", "April", "May", "June", "July", "August", "September",
   "October", "November", "December",
];

const DAYS: [&str; 7] = [
   "Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday",
];

/// When `id` was made, in milliseconds since the Unix epoch.
#[must_use]
pub const fn created(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// Whole days from `then` to `now`, both in local milliseconds, never below zero.
#[must_use]
pub fn days_between(then: i64, now: i64) -> i64 {
   (now.div_euclid(86_400_000) - then.div_euclid(86_400_000)).max(0)
}

/// "Today", "Yesterday" or "N days ago".
#[must_use]
pub fn ago(days: i64) -> String {
   match days {
      0 => "Today".to_owned(),
      1 => "Yesterday".to_owned(),
      _ => format!("{days} days ago"),
   }
}

/// The year, month (1 to 12) and day of `days` since the epoch.
#[must_use]
pub fn civil(days: i64) -> (i64, usize, i64) {
   let days = days + 719_468;
   let era = days.div_euclid(146_097);
   let doe = days - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   (year, usize::try_from(month).unwrap_or(1), day)
}

/// How the time of day is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
   pub hours24: bool,
   pub seconds: bool,
   pub weekday: bool,
}

/// `local` (milliseconds, already shifted to the local zone) as a stamp.
#[must_use]
pub fn stamp(local: i64, clock: Clock) -> String {
   let days = local.div_euclid(86_400_000);
   let secs = local.rem_euclid(86_400_000) / 1000;
   let (year, month, day) = civil(days);
   let (hour, minute, second) = (secs / 3600, secs % 3600 / 60, secs % 60);
   let weekday = if clock.weekday {
      format!("{} ", DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)])
   } else {
      String::new()
   };
   let seconds = if clock.seconds { format!(":{second:02}") } else { String::new() };
   let time = if clock.hours24 {
      format!("{hour:02}:{minute:02}{seconds}")
   } else {
      let half = if hour < 12 { "am" } else { "pm" };
      let shown = match hour % 12 {
         0 => 12,
         other => other,
      };
      format!("{shown}:{minute:02}{seconds} {half}")
   };
   format!("{weekday}{day} {} {year}, {time}", MONTHS[month - 1])
}

/// Parses a Discord timestamp like `2016-04-30T11:18:25.796000+00:00` to
/// milliseconds since the Unix epoch.
#[must_use]
pub fn parse_stamp(text: &str) -> Option<u64> {
   let (date, rest) = text.split_once('T')?;
   let mut date_parts = date.split('-');
   let year: i64 = date_parts.next()?.parse().ok()?;
   let month: i64 = date_parts.next()?.parse().ok()?;
   let day: i64 = date_parts.next()?.parse().ok()?;
   if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   let (clock, zone) = match rest.find(['+', '-', 'Z']) {
      Some(at) => (&rest[..at], &rest[at..]),
      None => (rest, "Z"),
   };
   let mut clock_parts = clock.split(':');
   let hour: i64 = clock_parts.next()?.parse().ok()?;
   let minute: i64 = clock_parts.next()?.parse().ok()?;
   let second_parts = clock_parts.next()?;
   let (second_text, millis_text) = second_parts.split_once('.').unwrap_or((second_parts, ""));
   let second: i64 = second_text.parse().ok()?;
   let millis: i64 = {
      let digits: String = millis_text.chars().filter(|ch| ch.is_ascii_digit()).take(3).collect();
      let mut padded = digits.clone();
      while padded.len() < 3 {
         padded.push('0');
      }
      padded.parse().unwrap_or(0)
   };
   if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=60).contains(&second) {
      return None;
   }
   let offset_ms: i64 = if zone == "Z" || zone.is_empty() {
      0
   } else {
      let sign: i64 = if zone.starts_with('-') { -1 } else { 1 };
      let body = &zone[1..];
      let (zh, zm) = match body.split_once(':') {
         Some((hours, minutes)) => (hours.parse::<i64>().ok()?, minutes.parse::<i64>().ok()?),
         None => (body.parse::<i64>().ok()?, 0),
      };
      sign * (zh * 3600 + zm * 60) * 1000
   };
   // Days since the epoch for the civil date (Howard Hinnant's algorithm).
   let y = if month <= 2 { year - 1 } else { year };
   let era = y.div_euclid(400);
   let yoe = y - era * 400;
   let mp = if month > 2 { month - 3 } else { month + 9 };
   let doy = (153 * mp + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + doe - 719_468;
   let local = days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + millis;
   u64::try_from(local - offset_ms).ok()
}

/// The lines a person menu row shows: when they joined, and optionally when
/// their account was made.
#[must_use]
pub fn lines(
   label: &str,
   joined_ms: Option<u64>,
   user_id: u64,
   now_ms: u64,
   offset_secs: i64,
   clock: Clock,
   also_account: bool,
) -> String {
   let shift = offset_secs * 1000;
   let now = i64::try_from(now_ms).unwrap_or(0) + shift;
   let mut out = Vec::new();
   if let Some(joined) = joined_ms {
      let then = i64::try_from(joined).unwrap_or(0) + shift;
      out.push(format!("{label}: {} ({})", stamp(then, clock), ago(days_between(then, now))));
   }
   if also_account {
      let made = i64::try_from(created(user_id)).unwrap_or(0) + shift;
      out.push(format!("Account created: {} ({})", stamp(made, clock), ago(days_between(made, now))));
   }
   out.join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   const PLAIN: Clock = Clock { hours24: false, seconds: true, weekday: false };

   #[test]
   fn stamps() {
      assert_eq!(stamp(1_462_015_105_796, PLAIN), "30 April 2016, 11:18:25 am");
      assert_eq!(stamp(0, PLAIN), "1 January 1970, 12:00:00 am");
      assert_eq!(stamp(12 * 3_600_000, PLAIN), "1 January 1970, 12:00:00 pm");
      let full = Clock { hours24: true, seconds: false, weekday: true };
      assert_eq!(stamp(1_462_015_105_796, full), "Saturday 30 April 2016, 11:18");
   }

   #[test]
   fn parses_discord_timestamps() {
      assert_eq!(parse_stamp("2016-04-30T11:18:25.796000+00:00"), Some(1_462_015_105_796));
      assert_eq!(parse_stamp("2016-04-30T11:18:25Z"), Some(1_462_015_105_000));
      assert_eq!(parse_stamp("2016-04-30T13:18:25+02:00"), Some(1_462_015_105_000));
      assert_eq!(parse_stamp("2016-04-30T06:18:25-05:00"), Some(1_462_015_105_000));
      assert_eq!(parse_stamp("garbage"), None);
      assert_eq!(parse_stamp("2016-13-01T00:00:00Z"), None);
   }

   #[test]
   fn lines_join() {
      let id = 175_928_847_299_117_063;
      let now = 1_462_015_105_796 + 3 * 86_400_000;
      assert_eq!(
         lines("Member since", Some(1_462_015_105_796), id, now, 0, PLAIN, true),
         "Member since: 30 April 2016, 11:18:25 am (3 days ago)\nAccount created: 30 April 2016, 11:18:25 am (3 days ago)"
      );
      assert_eq!(
         lines("Member since", None, id, now, 0, PLAIN, false),
         ""
      );
   }
}
