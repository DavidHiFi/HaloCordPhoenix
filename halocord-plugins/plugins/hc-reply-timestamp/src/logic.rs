//! Plain pieces of Reply Timestamp: message times from ids, local dates and
//! clocks, and the bracketed line the original draws.

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// Unix milliseconds `id` was made at.
#[must_use]
pub fn sent_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// Days from 1970-01-01 to `year`-`month`-`day` (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = if year >= 0 { year } else { year - 399 } / 400;
   let yoe = year - era * 400;
   let mp = i64::from((month + 9) % 12);
   let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// The (year, month, day) of Unix second `local`, the inverse of the above.
fn civil_from_days(day_number: i64) -> (i64, u32, u32) {
   let z = day_number + 719_468;
   let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let year = yoe + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
   let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
   (if month <= 2 { year + 1 } else { year }, month, day)
}

fn fields_at(ms: u64, offset_ms: i64) -> (i64, u32, u32, u32, u32) {
   let local = i64::try_from(ms / 1000).unwrap_or(0) + offset_ms / 1000;
   let days = local.div_euclid(86_400);
   let secs = local.rem_euclid(86_400);
   let (year, month, day) = civil_from_days(days);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "seconds in a day")]
   let (hour, minute) = ((secs / 3600) as u32, (secs / 60 % 60) as u32);
   (year, month, day, hour, minute)
}

/// Whether two instants fall on the same local day.
#[must_use]
pub fn same_day(a_ms: u64, b_ms: u64, offset_ms: i64) -> bool {
   let day = |ms: u64| {
      (i64::try_from(ms / 1000).unwrap_or(0) + offset_ms / 1000).div_euclid(86_400)
   };
   day(a_ms) == day(b_ms)
}

/// `h:mm AM` at `ms` shifted by `offset_ms`.
#[must_use]
pub fn clock(ms: u64, offset_ms: i64) -> String {
   let (_, _, _, hour, minute) = fields_at(ms, offset_ms);
   let half = if hour < 12 { "AM" } else { "PM" };
   let hour = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{hour}:{minute:02} {half}")
}

/// `M/D/YYYY` at `ms` shifted by `offset_ms`.
#[must_use]
pub fn date(ms: u64, offset_ms: i64) -> String {
   let (year, month, day, _, _) = fields_at(ms, offset_ms);
   format!("{month}/{day}/{year}")
}

/// The whole line: a time alone on the same day, a date and time otherwise,
/// inside brackets, with `prefix` before the numbers when set. This matches
/// the original's same-day rule.
#[must_use]
pub fn line(prefix: &str, reference_ms: u64, own_ms: u64, offset_ms: i64) -> String {
   let when = if same_day(reference_ms, own_ms, offset_ms) {
      clock(reference_ms, offset_ms)
   } else {
      format!("{}, {}", date(reference_ms, offset_ms), clock(reference_ms, offset_ms))
   };
   let prefix = prefix.trim();
   if prefix.is_empty() {
      format!("[{when}]")
   } else {
      format!("[{prefix} {when}]")
   }
}

/// Reads an ISO 8601 timestamp (`2024-06-01T15:34:21.250Z`, offsets allowed)
/// as Unix milliseconds. None when it does not parse.
#[must_use]
pub fn parse_ms(text: &str) -> Option<u64> {
   let bytes = text.as_bytes();
   let number = |start: usize, len: usize| -> Option<i64> {
      text.get(start..start + len)?.parse().ok()
   };
   if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
      return None;
   }
   let year = number(0, 4)?;
   let month = u32::try_from(number(5, 2)?).ok()?;
   let day = u32::try_from(number(8, 2)?).ok()?;
   let hour = number(11, 2)?;
   let minute = number(14, 2)?;
   let second = number(17, 2)?;
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   let mut at = 19;
   let mut millis: i64 = 0;
   if bytes.get(at) == Some(&b'.') {
      let begin = at + 1;
      let mut end = begin;
      while bytes.get(end).is_some_and(u8::is_ascii_digit) {
         end += 1;
      }
      if end == begin {
         return None;
      }
      let digits = text.get(begin..end)?;
      let taken: String = digits.chars().take(3).collect();
      let padded = format!("{taken:0<3}");
      millis = padded.parse().ok()?;
      at = end;
   }
   let mut offset_ms: i64 = 0;
   match bytes.get(at) {
      Some(b'Z') => {},
      Some(sign @ (b'+' | b'-')) => {
         let oh = number(at + 1, 2)?;
         let om = if bytes.get(at + 3) == Some(&b':') {
            number(at + 4, 2)?
         } else {
            number(at + 3, 2)?
         };
         if oh > 23 || om > 59 {
            return None;
         }
         offset_ms = (oh * 3600 + om * 60) * 1000;
         if *sign == b'-' {
            offset_ms = -offset_ms;
         }
      },
      _ => return None,
   }
   let days = days_from_civil(year, month, day);
   let total = (((days * 86_400 + hour * 3600 + minute * 60 + second) * 1000 + millis) - offset_ms)
      .max(0);
   u64::try_from(total).ok()
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Made-up id from 2024-06-01 15:34:21.250 UTC.
   const REF: u64 = (1_717_256_061_250 - DISCORD_EPOCH) << 22;
   /// Two hours later the same UTC day.
   const OWN: u64 = (1_717_256_061_250 + 7_200_000 - DISCORD_EPOCH) << 22;
   /// The next UTC day.
   const NEXT: u64 = (1_717_256_061_250 + 40_000_000 - DISCORD_EPOCH) << 22;

   #[test]
   fn reads_times_from_ids() {
      assert_eq!(sent_ms(REF), 1_717_256_061_250);
      assert!(same_day(sent_ms(REF), sent_ms(OWN), 0));
      assert!(!same_day(sent_ms(REF), sent_ms(NEXT), 0));
      // A -10h offset moves both back a day together.
      assert!(same_day(sent_ms(REF), sent_ms(OWN), -36_000_000));
   }

   #[test]
   fn formats_like_the_original() {
      assert_eq!(line("", sent_ms(REF), sent_ms(OWN), 0), "[3:34 PM]");
      assert_eq!(line("", sent_ms(REF), sent_ms(NEXT), 0), "[6/1/2024, 3:34 PM]");
      assert_eq!(line("Replied", sent_ms(REF), sent_ms(OWN), 0), "[Replied 3:34 PM]");
      assert_eq!(clock(sent_ms(REF), 36_000_000), "1:34 AM");
      assert_eq!(date(sent_ms(REF), 36_000_000), "6/2/2024");
   }

   #[test]
   fn parses_iso_timestamps() {
      assert_eq!(parse_ms("2024-06-01T15:34:21.250Z"), Some(1_717_256_061_250));
      assert_eq!(parse_ms("2024-06-01T15:34:21Z"), Some(1_717_256_061_000));
      assert_eq!(parse_ms("2024-06-01T17:34:21+02:00"), Some(1_717_256_061_000));
      assert_eq!(parse_ms("2024-06-01T10:34:21-05:00"), Some(1_717_256_061_000));
      assert_eq!(parse_ms("not a time"), None);
      assert_eq!(parse_ms("2024-13-01T15:34:21Z"), None);
   }
}
