//! Moment-style time formats, read from a message id and the clock offset.
//! Kept free of the SDK so it tests on the host.
//!
//! The web original formatted Discord's own timestamp in place, in cozy,
//! compact, tooltip and screen-reader spots. Phoenix draws the timestamp
//! itself and gives plugins only a line under the message, so this writes the
//! cozy format there; the hover and screen-reader spots have no Phoenix door.

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;
const DAY_MS: i128 = 86_400_000;

const MONTHS: [&str; 12] = [
   "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
   "December",
];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Unix milliseconds `id` was made at.
pub fn sent_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// The four formats `[calendar]` picks between, as the web original stored them.
pub struct Calendar<'a> {
   pub same_day:  &'a str,
   pub last_day:  &'a str,
   pub last_week: &'a str,
   pub same_else: &'a str,
}

struct Moment {
   year:    i64,
   month:   u32,
   day:     u32,
   hour:    u32,
   minute:  u32,
   second:  u32,
   millis:  u32,
   weekday: usize,
}

fn at(ms: u64, offset_minutes: i32) -> Moment {
   let local = i128::from(ms) + i128::from(offset_minutes) * 60_000;
   let days = local.div_euclid(DAY_MS);
   let within = local.rem_euclid(DAY_MS);
   // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let day_of_era = shifted.rem_euclid(146_097);
   let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let mut year = year_of_era + era * 400;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_prime = (5 * day_of_year + 2) / 153;
   let day = u32::try_from(day_of_year - (153 * month_prime + 2) / 5 + 1).unwrap_or(1);
   let month = u32::try_from(month_prime + if month_prime < 10 { 3 } else { -9 }).unwrap_or(1);
   if month <= 2 {
      year += 1;
   }
   Moment {
      year: i64::try_from(year).unwrap_or(0),
      month,
      day,
      hour: u32::try_from(within / 3_600_000).unwrap_or(0),
      minute: u32::try_from(within / 60_000 % 60).unwrap_or(0),
      second: u32::try_from(within / 1000 % 60).unwrap_or(0),
      millis: u32::try_from(within % 1000).unwrap_or(0),
      // 1970-01-01 was a Thursday, index 4 with Sunday first.
      weekday: usize::try_from((days + 4).rem_euclid(7)).unwrap_or(0),
   }
}

fn day_number(ms: u64, offset_minutes: i32) -> i128 {
   (i128::from(ms) + i128::from(offset_minutes) * 60_000).div_euclid(DAY_MS)
}

fn hour12(hour: u32) -> u32 {
   match hour % 12 {
      0 => 12,
      other => other,
   }
}

fn ordinal(day: u32) -> String {
   let suffix = match (day % 10, day % 100) {
      (1, 11) | (2, 12) | (3, 13) => "th",
      (1, _) => "st",
      (2, _) => "nd",
      (3, _) => "rd",
      _ => "th",
   };
   format!("{day}{suffix}")
}

/// The moment locale presets the formats people copy use (`LT`, `LLLL`, ...).
fn preset(token: &str) -> Option<&'static str> {
   Some(match token {
      "LT" => "h:mm A",
      "LTS" => "h:mm:ss A",
      "L" => "MM/DD/YYYY",
      "LL" => "MMMM D, YYYY",
      "LLL" => "MMMM D, YYYY h:mm A",
      "LLLL" => "dddd, MMMM D, YYYY h:mm A",
      "l" => "M/D/YYYY",
      "ll" => "MMM D, YYYY",
      "lll" => "MMM D, YYYY h:mm A",
      "llll" => "ddd, MMM D, YYYY h:mm A",
      _ => return None,
   })
}

/// One moment token's text for `m`, or none when `token` is not one.
fn token_text(token: &str, m: &Moment) -> Option<String> {
   if let Some(pattern) = preset(token) {
      return Some(pattern.to_owned());
   }
   let month_name = MONTHS[(m.month.saturating_sub(1) as usize).min(11)];
   let weekday_name = WEEKDAYS[m.weekday.min(6)];
   Some(match token {
      "YYYY" => format!("{:04}", m.year),
      "YY" => format!("{:02}", m.year.rem_euclid(100)),
      "MMMM" => month_name.to_owned(),
      "MMM" => month_name[..3].to_owned(),
      "MM" => format!("{:02}", m.month),
      "M" => m.month.to_string(),
      "DD" => format!("{:02}", m.day),
      "D" => m.day.to_string(),
      "Do" => ordinal(m.day),
      "dddd" => weekday_name.to_owned(),
      "ddd" => weekday_name[..3].to_owned(),
      "d" => m.weekday.to_string(),
      "HH" => format!("{:02}", m.hour),
      "H" => m.hour.to_string(),
      "hh" => format!("{:02}", hour12(m.hour)),
      "h" => hour12(m.hour).to_string(),
      "mm" => format!("{:02}", m.minute),
      "m" => m.minute.to_string(),
      "ss" => format!("{:02}", m.second),
      "s" => m.second.to_string(),
      "SSS" => format!("{:03}", m.millis),
      "A" => if m.hour < 12 { "AM" } else { "PM" }.to_owned(),
      "a" => if m.hour < 12 { "am" } else { "pm" }.to_owned(),
      _ => return None,
   })
}

const TOKENS: [&str; 33] = [
   "LLLL", "llll", "YYYY", "MMMM", "dddd", "LLL", "lll", "LTS", "MMM", "ddd", "SSS", "YY", "MM", "DD", "Do", "HH",
   "hh", "mm", "ss", "LL", "ll", "LT", "M", "D", "d", "H", "h", "m", "s", "A", "a", "L", "l",
];

/// `pattern` with moment tokens filled in and `[...]` kept as literal text,
/// the way moment itself does.
fn expand(ms: u64, offset_minutes: i32, pattern: &str) -> String {
   let m = at(ms, offset_minutes);
   let mut out = String::with_capacity(pattern.len());
   let chars: Vec<char> = pattern.chars().collect();
   let final_bracket = chars.iter().rposition(|c| *c == ']').unwrap_or_default();
   let mut at_index = 0;
   while at_index < chars.len() {
      if at_index < final_bracket && chars[at_index] == '[' {
         let mut end = at_index + 1;
         while end < chars.len() && chars[end] != ']' {
            end += 1;
         }
         if end < chars.len() {
            out.extend(&chars[at_index + 1..end]);
            at_index = end + 1;
            continue;
         }
      }
      let rest: String = chars[at_index..].iter().take(16).collect();
      match TOKENS.iter().find(|token| rest.starts_with(**token)) {
         Some(token) => {
            // A preset expands to a pattern, which fills in like any other.
            let text = token_text(token, &m).unwrap_or_default();
            if preset(token).is_some() {
               out.push_str(&expand(ms, offset_minutes, &text));
            } else {
               out.push_str(&text);
            }
            at_index += token.len();
         },
         None => {
            out.push(chars[at_index]);
            at_index += 1;
         },
      }
   }
   out
}

fn replace_first(text: &str, needle: &str, with: &str) -> String {
   match text.find(needle) {
      Some(found) => format!("{}{}{}", &text[..found], with, &text[found + needle.len()..]),
      None => text.to_owned(),
   }
}

/// Which calendar format `ms` takes against `now_ms`, the way moment buckets
/// them. Tomorrow and next week keep moment's own wording: the web original
/// never let people set those two.
fn bucket_format<'a>(ms: u64, now_ms: u64, offset_minutes: i32, cal: &'a Calendar<'a>) -> &'a str {
   let diff = day_number(ms, offset_minutes) - day_number(now_ms, offset_minutes);
   match diff {
      0 => cal.same_day,
      -1 => cal.last_day,
      -6..=-2 => cal.last_week,
      1 => "[Tomorrow at] LT",
      2..=6 => "dddd [at] LT",
      _ => cal.same_else,
   }
}

/// `ms` from `now_ms` in words, like moment's `fromNow` with the thresholds
/// the web original set (a minute runs to a full hour of minutes).
#[must_use]
pub fn relative(ms: u64, now_ms: u64) -> String {
   let past = now_ms >= ms;
   let seconds = f64::from(u32::try_from(now_ms.abs_diff(ms) / 1000).unwrap_or(0));
   let words = if seconds < 60.0 {
      "a few seconds".to_owned()
   } else {
      let minutes = (seconds / 60.0).round();
      if minutes < 60.0 {
         if minutes <= 1.0 { "a minute".to_owned() } else { format!("{minutes:.0} minutes") }
      } else {
         let hours = (minutes / 60.0).round();
         if hours < 22.0 {
            if hours <= 1.0 { "an hour".to_owned() } else { format!("{hours:.0} hours") }
         } else {
            let days = (hours / 24.0).round();
            if days < 26.0 {
               if days <= 1.0 { "a day".to_owned() } else { format!("{days:.0} days") }
            } else {
               let months = (days / 30.436_875).round();
               if months < 11.0 {
                  if months <= 1.0 { "a month".to_owned() } else { format!("{months:.0} months") }
               } else {
                  let years = (months / 12.0).round();
                  if years <= 1.0 { "a year".to_owned() } else { format!("{years:.0} years") }
               }
            }
         }
      }
   };
   if past { format!("{words} ago") } else { format!("in {words}") }
}

/// `template` filled in for `ms`, with `[calendar]` and `[relative]` swapped
/// in afterwards, in the web original's order.
#[must_use]
pub fn render(ms: u64, now_ms: u64, offset_minutes: i32, template: &str, cal: &Calendar<'_>) -> String {
   let out = expand(ms, offset_minutes, template);
   let calendar = expand(ms, offset_minutes, bucket_format(ms, now_ms, offset_minutes, cal));
   let out = replace_first(&out, "calendar", &calendar);
   replace_first(&out, "relative", &relative(ms, now_ms))
}

#[cfg(test)]
mod tests {
   use super::*;

   /// 2024-06-01 15:34:21.250 UTC, a Saturday.
   const MS: u64 = 1_717_256_061_250;
   const DAY: u64 = 86_400_000;
   const CAL: Calendar<'_> = Calendar {
      same_day:  "[Today at] HH:mm:ss",
      last_day:  "[Yesterday at] HH:mm:ss",
      last_week: "ddd DD.MM.YYYY HH:mm:ss",
      same_else: "ddd DD.MM.YYYY HH:mm:ss",
   };

   #[test]
   fn fills_moment_tokens() {
      assert_eq!(render(MS, MS, 0, "HH:mm:ss", &CAL), "15:34:21");
      assert_eq!(render(MS, MS, 0, "h:mm A", &CAL), "3:34 PM");
      assert_eq!(render(MS, MS, 0, "hh:mm:ss a", &CAL), "03:34:21 pm");
      assert_eq!(render(MS, MS, 0, "YYYY-MM-DD", &CAL), "2024-06-01");
      assert_eq!(render(MS, MS, 0, "dddd, MMMM D, YYYY", &CAL), "Saturday, June 1, 2024");
      assert_eq!(render(MS, MS, 0, "Do MMM", &CAL), "1st Jun");
      assert_eq!(render(MS, MS, 0, "LT", &CAL), "3:34 PM");
      assert_eq!(render(MS, MS, 0, "LLLL", &CAL), "Saturday, June 1, 2024 3:34 PM");
      assert_eq!(render(MS, MS, 0, "[Today at] HH:mm:ss", &CAL), "Today at 15:34:21");
   }

   #[test]
   fn calendar_buckets_by_day() {
      assert_eq!(render(MS, MS, 0, "[calendar]", &CAL), "Today at 15:34:21");
      assert_eq!(render(MS, MS + DAY, 0, "[calendar]", &CAL), "Yesterday at 15:34:21");
      assert_eq!(render(MS, MS + 4 * DAY, 0, "[calendar]", &CAL), "Sat 01.06.2024 15:34:21");
      assert_eq!(render(MS, MS + 40 * DAY, 0, "[calendar]", &CAL), "Sat 01.06.2024 15:34:21");
      assert_eq!(render(MS + DAY, MS, 0, "[calendar]", &CAL), "Tomorrow at 3:34 PM");
   }

   #[test]
   fn relative_words() {
      assert_eq!(relative(MS, MS + 10_000), "a few seconds ago");
      assert_eq!(relative(MS, MS + 90_000), "2 minutes ago");
      assert_eq!(relative(MS, MS + 3_600_000), "an hour ago");
      assert_eq!(relative(MS, MS + 2 * DAY), "2 days ago");
      assert_eq!(relative(MS, MS + 40 * DAY), "a month ago");
      assert_eq!(relative(MS + 3_600_000, MS), "in an hour");
   }

   #[test]
   fn offset_rolls_the_date() {
      assert_eq!(render(MS, MS, 600, "YYYY-MM-DD HH:mm", &CAL), "2024-06-02 01:34");
      assert_eq!(render(MS, MS, -960, "YYYY-MM-DD ddd HH:mm", &CAL), "2024-05-31 Fri 23:34");
   }

   #[test]
   fn reads_sent_time_from_an_id() {
      let id = (MS - DISCORD_EPOCH) << 22;
      assert_eq!(sent_ms(id), MS);
   }
}
