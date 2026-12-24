//! Reading durations like `24m` and zoned times like `UTC 02:45` or `Europe/Berlin 15:00`, and
//! the timestamp mentions offered for them.

const DAY_MS: i64 = 86_400_000;
/// The widest time a JavaScript date holds, which is as far as Discord shows.
const MAX_MS: i64 = 8_640_000_000_000_000;
/// Longer text is never a time, and skipping it keeps each keystroke cheap.
pub const MOST_TYPED: usize = 64;

/// One timestamp mention and an optional note on what it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
   pub seconds: i64,
   pub style:   char,
   pub note:    Option<&'static str>,
}

impl Row {
   pub fn mention(&self) -> String {
      format!("<t:{}:{}>", self.seconds, self.style)
   }
}

/// When summer time applies, by region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Summer {
   None,
   /// Last Sunday of March to last Sunday of October, at 01:00 UTC.
   Europe,
   /// Second Sunday of March to first Sunday of November, at 02:00 local.
   America,
   /// First Sunday of October to first Sunday of April, at 02:00 standard time.
   Australia,
   /// Last Sunday of September to first Sunday of April, at 02:00 standard time.
   NewZealand,
}

/// Named zones and their standard offsets in minutes east of UTC. Summer time follows the
/// region's current rule, so dates before a rule changed can be an hour off.
const ZONES: &[(&str, i32, Summer)] = &[
   ("africa/johannesburg", 120, Summer::None),
   ("africa/lagos", 60, Summer::None),
   ("africa/nairobi", 180, Summer::None),
   ("america/anchorage", -540, Summer::America),
   ("america/argentina/buenos_aires", -180, Summer::None),
   ("america/bogota", -300, Summer::None),
   ("america/chicago", -360, Summer::America),
   ("america/denver", -420, Summer::America),
   ("america/detroit", -300, Summer::America),
   ("america/edmonton", -420, Summer::America),
   ("america/halifax", -240, Summer::America),
   ("america/lima", -300, Summer::None),
   ("america/los_angeles", -480, Summer::America),
   ("america/mexico_city", -360, Summer::None),
   ("america/new_york", -300, Summer::America),
   ("america/phoenix", -420, Summer::None),
   ("america/sao_paulo", -180, Summer::None),
   ("america/st_johns", -210, Summer::America),
   ("america/toronto", -300, Summer::America),
   ("america/vancouver", -480, Summer::America),
   ("america/winnipeg", -360, Summer::America),
   ("asia/bangkok", 420, Summer::None),
   ("asia/calcutta", 330, Summer::None),
   ("asia/dhaka", 360, Summer::None),
   ("asia/dubai", 240, Summer::None),
   ("asia/ho_chi_minh", 420, Summer::None),
   ("asia/hong_kong", 480, Summer::None),
   ("asia/jakarta", 420, Summer::None),
   ("asia/karachi", 300, Summer::None),
   ("asia/kathmandu", 345, Summer::None),
   ("asia/kolkata", 330, Summer::None),
   ("asia/manila", 480, Summer::None),
   ("asia/riyadh", 180, Summer::None),
   ("asia/seoul", 540, Summer::None),
   ("asia/shanghai", 480, Summer::None),
   ("asia/singapore", 480, Summer::None),
   ("asia/taipei", 480, Summer::None),
   ("asia/tehran", 210, Summer::None),
   ("asia/tokyo", 540, Summer::None),
   ("atlantic/reykjavik", 0, Summer::None),
   ("australia/adelaide", 570, Summer::Australia),
   ("australia/brisbane", 600, Summer::None),
   ("australia/canberra", 600, Summer::Australia),
   ("australia/darwin", 570, Summer::None),
   ("australia/hobart", 600, Summer::Australia),
   ("australia/melbourne", 600, Summer::Australia),
   ("australia/perth", 480, Summer::None),
   ("australia/sydney", 600, Summer::Australia),
   ("etc/utc", 0, Summer::None),
   ("europe/amsterdam", 60, Summer::Europe),
   ("europe/athens", 120, Summer::Europe),
   ("europe/berlin", 60, Summer::Europe),
   ("europe/brussels", 60, Summer::Europe),
   ("europe/bucharest", 120, Summer::Europe),
   ("europe/copenhagen", 60, Summer::Europe),
   ("europe/dublin", 0, Summer::Europe),
   ("europe/helsinki", 120, Summer::Europe),
   ("europe/istanbul", 180, Summer::None),
   ("europe/kyiv", 120, Summer::Europe),
   ("europe/lisbon", 0, Summer::Europe),
   ("europe/london", 0, Summer::Europe),
   ("europe/madrid", 60, Summer::Europe),
   ("europe/moscow", 180, Summer::None),
   ("europe/oslo", 60, Summer::Europe),
   ("europe/paris", 60, Summer::Europe),
   ("europe/prague", 60, Summer::Europe),
   ("europe/rome", 60, Summer::Europe),
   ("europe/stockholm", 60, Summer::Europe),
   ("europe/vienna", 60, Summer::Europe),
   ("europe/warsaw", 60, Summer::Europe),
   ("europe/zurich", 60, Summer::Europe),
   ("pacific/auckland", 720, Summer::NewZealand),
   ("pacific/honolulu", -600, Summer::None),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zone {
   /// Minutes east of UTC.
   Fixed(i32),
   Named(i32, Summer),
}

/// Days since 1970-01-01 for a civil date.
fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
   era * 146_097 + of_cycle - 719_468
}

/// The civil date of a day count from 1970-01-01, as (year, month, day).
pub fn civil(days: i64) -> (i64, i64, i64) {
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let of_era = shifted - era * 146_097;
   let of_cycle = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
   let of_year = of_era - (365 * of_cycle + of_cycle / 4 - of_cycle / 100);
   let shifted_month = (5 * of_year + 2) / 153;
   let day = of_year - (153 * shifted_month + 2) / 5 + 1;
   let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
   (of_cycle + era * 400 + i64::from(month <= 2), month, day)
}

/// 0 for Sunday through 6 for Saturday.
pub fn weekday(days: i64) -> i64 {
   (days + 4).rem_euclid(7)
}

/// The day count of the `nth` Sunday (1 based) of a month, or its last one when `nth` is 0.
fn sunday(year: i64, month: i64, nth: i64) -> i64 {
   if nth == 0 {
      let next = if month == 12 { days(year + 1, 1, 1) } else { days(year, month + 1, 1) };
      let last = next - 1;
      return last - weekday(last);
   }
   let first = days(year, month, 1);
   first + (7 - weekday(first)) % 7 + (nth - 1) * 7
}

/// Whether summer time is on at `utc_ms` under `rule` for a zone `standard` minutes east.
fn summer(rule: Summer, standard: i32, utc_ms: i64) -> bool {
   let standard_ms = i64::from(standard) * 60_000;
   let local = utc_ms + standard_ms;
   let (year, ..) = civil(local.div_euclid(DAY_MS));
   let at = |day: i64, hour: i64| day * DAY_MS + hour * 3_600_000;
   match rule {
      Summer::None => false,
      Summer::Europe => {
         utc_ms >= at(sunday(year, 3, 0), 1) && utc_ms < at(sunday(year, 10, 0), 1)
      },
      Summer::America => {
         // 02:00 standard time to 02:00 summer time, which is 01:00 standard.
         local >= at(sunday(year, 3, 2), 2) && local < at(sunday(year, 11, 1), 1)
      },
      Summer::Australia => {
         !(local >= at(sunday(year, 4, 1), 2) && local < at(sunday(year, 10, 1), 2))
      },
      Summer::NewZealand => {
         !(local >= at(sunday(year, 4, 1), 2) && local < at(sunday(year, 9, 0), 2))
      },
   }
}

/// Minutes east of UTC that `zone` is at `utc_ms`.
pub fn offset(zone: Zone, utc_ms: i64) -> i32 {
   match zone {
      Zone::Fixed(minutes) => minutes,
      Zone::Named(standard, rule) => standard + if summer(rule, standard, utc_ms) { 60 } else { 0 },
   }
}

/// A zone named the way the original takes it: `UTC`, `GMT+2`, `utc-03:30` or a region name.
pub fn zone(text: &str) -> Option<Zone> {
   let lower = text.trim().to_ascii_lowercase();
   if let Some(rest) = lower.strip_prefix("utc").or_else(|| lower.strip_prefix("gmt")) {
      let rest = rest.trim();
      if rest.is_empty() {
         return Some(Zone::Fixed(0));
      }
      let (sign, digits) = match rest.as_bytes()[0] {
         b'+' => (1, rest[1..].trim()),
         b'-' => (-1, rest[1..].trim()),
         _ => return None,
      };
      let (hours, minutes) = match digits.split_once(':') {
         Some((hours, minutes)) => (hours, minutes),
         None if digits.is_ascii() && digits.len() > 2 => digits.split_at(digits.len() - 2),
         None => (digits, "0"),
      };
      let hours: i32 = hours.parse().ok().filter(|hours| *hours <= 14)?;
      let minutes: i32 = minutes.parse().ok().filter(|minutes| *minutes < 60)?;
      if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit() || byte == b':') {
         return None;
      }
      return Some(Zone::Fixed(sign * (hours * 60 + minutes)));
   }
   ZONES.iter().find(|(name, ..)| *name == lower).map(|(_, standard, rule)| Zone::Named(*standard, *rule))
}

/// Reads `9`, `0300`, `15:00`, `2:45pm` or `11 am` as (hour, minute) on a 24 hour clock.
pub fn clock(text: &str) -> Option<(i64, i64)> {
   let lower = text.trim().to_ascii_lowercase();
   let (digits, meridiem) = match lower.strip_suffix("am").or_else(|| lower.strip_suffix("pm")) {
      Some(rest) => (rest.trim_end(), Some(lower.ends_with("pm"))),
      None => (lower.as_str(), None),
   };
   let (hour, minute) = match digits.split_once(':') {
      Some((hour, minute)) => (hour, minute),
      None if digits.is_ascii() && digits.len() > 2 => digits.split_at(digits.len() - 2),
      None => (digits, "0"),
   };
   if hour.is_empty() || hour.len() > 2 || (digits.contains(':') && minute.len() != 2) {
      return None;
   }
   let hour: i64 = hour.parse().ok()?;
   let minute: i64 = minute.parse().ok().filter(|minute| *minute <= 59)?;
   match meridiem {
      Some(pm) if (1..=12).contains(&hour) => Some((hour % 12 + if pm { 12 } else { 0 }, minute)),
      Some(_) => None,
      None if hour <= 23 => Some((hour, minute)),
      None => None,
   }
}

/// Splits `UTC 02:45`, `0300 GMT+2` or `Europe/Berlin 15:00` into the zone and the clock time.
fn zoned(text: &str) -> Option<(Zone, i64, i64)> {
   let looks_like_time = |part: &str| part.bytes().next().is_some_and(|byte| byte.is_ascii_digit());
   let words: Vec<&str> = text.split_whitespace().collect();
   // The zone is the first or the last word; `GMT +2` and `2:45 pm` may span two words each.
   for split in 1..words.len() {
      let (head, tail) = (words[..split].join(" "), words[split..].join(" "));
      let (zone_text, time_text) = if looks_like_time(&head) { (tail, head) } else { (head, tail) };
      if let (Some(zone), Some((hour, minute))) = (zone(&zone_text), clock(&time_text)) {
         return Some((zone, hour, minute));
      }
   }
   // `UTC02:45` and `0300gmt+2` with no space.
   let lower = text.to_ascii_lowercase();
   for cut in 1..lower.len() {
      if !lower.is_char_boundary(cut) {
         continue;
      }
      let (head, tail) = lower.split_at(cut);
      let (zone_text, time_text) = if looks_like_time(head) { (tail, head) } else { (head, tail) };
      if let (Some(zone), Some((hour, minute))) = (zone(zone_text), clock(time_text)) {
         return Some((zone, hour, minute));
      }
   }
   None
}

/// Seconds in `24m`, `2 hours`, `1d 12h` or `-1.5h`, and whether seconds were named.
pub fn duration(text: &str) -> Option<(f64, bool)> {
   let trimmed = text.trim();
   let (sign, rest) = match trimmed.as_bytes().first()? {
      b'+' => (1.0, trimmed[1..].trim_start()),
      b'-' => (-1.0, trimmed[1..].trim_start()),
      _ => (1.0, trimmed),
   };
   let lower = rest.to_ascii_lowercase();
   let mut chars = lower.char_indices().peekable();
   let (mut total, mut parts, mut named_seconds) = (0.0, 0, false);
   while chars.peek().is_some() {
      let start = chars.peek()?.0;
      while chars.next_if(|(_, char)| char.is_ascii_digit()).is_some() {}
      if chars.next_if(|(_, char)| *char == '.').is_some() {
         let before = chars.peek().map(|(at, _)| *at);
         while chars.next_if(|(_, char)| char.is_ascii_digit()).is_some() {}
         if chars.peek().map(|(at, _)| *at) == before {
            return None;
         }
      }
      let end = chars.peek().map_or(lower.len(), |(at, _)| *at);
      let amount: f64 = lower[start..end].parse().ok()?;
      while chars.next_if(|(_, char)| char.is_whitespace()).is_some() {}
      let unit_start = chars.peek().map_or(lower.len(), |(at, _)| *at);
      while chars.next_if(|(_, char)| char.is_ascii_alphabetic()).is_some() {}
      let unit_end = chars.peek().map_or(lower.len(), |(at, _)| *at);
      let unit = &lower[unit_start..unit_end];
      let seconds = match unit {
         "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
         "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
         "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
         "d" | "day" | "days" => 86_400.0,
         "w" | "wk" | "wks" | "week" | "weeks" => 604_800.0,
         _ => return None,
      };
      named_seconds |= seconds == 1.0;
      total += amount * seconds;
      parts += 1;
      while chars.next_if(|(_, char)| char.is_whitespace()).is_some() {}
   }
   (parts > 0).then_some((sign * total, named_seconds))
}

/// `Today`, `Tomorrow` or `Yesterday` for a time against now, both on the local calendar.
pub fn day_note(at_ms: i64, at_offset: i32, now_ms: i64, now_offset: i32) -> Option<&'static str> {
   let day = |ms: i64, offset: i32| (ms + i64::from(offset) * 60_000).div_euclid(DAY_MS);
   match day(at_ms, at_offset) - day(now_ms, now_offset) {
      0 => Some("Today"),
      1 => Some("Tomorrow"),
      -1 => Some("Yesterday"),
      _ => None,
   }
}

/// The four mentions offered for one moment, the first with its day note.
fn group(ms: i64, style: char, note: Option<&'static str>) -> Vec<Row> {
   let seconds = (ms as f64 / 1000.0).round() as i64;
   let mut rows = vec![Row { seconds, style, note }];
   rows.extend(['f', 'F', 'R'].map(|style| Row { seconds, style, note: None }));
   rows
}

/// Everything offered for `typed` at `now_ms`, with `local` giving the viewer's offset in
/// minutes east of UTC at a moment. Empty when `typed` is no duration or zoned time.
pub fn rows(typed: &str, now_ms: i64, local: &dyn Fn(i64) -> i32) -> Vec<Row> {
   let trimmed = typed.trim();
   if trimmed.is_empty() || trimmed.len() > MOST_TYPED {
      return Vec::new();
   }
   let note = |ms: i64| day_note(ms, local(ms), now_ms, local(now_ms));
   if let Some((seconds, named_seconds)) = duration(trimmed) {
      let ms = now_ms as f64 + seconds * 1000.0;
      if !ms.is_finite() || ms.abs() >= MAX_MS as f64 {
         return Vec::new();
      }
      let ms = ms as i64;
      return group(ms, if named_seconds { 'S' } else { 's' }, note(ms));
   }
   let Some((zone, hour, minute)) = zoned(trimmed) else {
      return Vec::new();
   };
   let zone_now = now_ms + i64::from(offset(zone, now_ms)) * 60_000;
   let wall_today = zone_now.div_euclid(DAY_MS) * DAY_MS + hour * 3_600_000 + minute * 60_000;
   // The wall time in UTC, trying the offsets a day either side for a summer time change.
   let at = |day: i64| {
      let wall = wall_today + day * DAY_MS;
      let before = offset(zone, wall - DAY_MS);
      let after = offset(zone, wall + DAY_MS);
      let mut tries = [before, after];
      tries.sort_by_key(|t| std::cmp::Reverse(*t));
      let valid = tries.into_iter().find(|tried| offset(zone, wall - i64::from(*tried) * 60_000) == *tried);
      wall - i64::from(valid.unwrap_or(before)) * 60_000
   };
   let today = at(0);
   let next = if today < now_ms { at(1) } else { today };
   let mut rows = vec![Row { seconds: (next as f64 / 1000.0).round() as i64, style: 't', note: Some("Time only") }];
   if next != today {
      rows.extend(group(next, 's', note(next)));
   }
   rows.extend(group(today, 's', note(today)));
   rows
}

/// What a style shows, for the list.
pub fn style_name(style: char) -> &'static str {
   match style {
      't' => "short time",
      'T' => "long time",
      'd' => "short date",
      'D' => "long date",
      'f' => "date and time",
      'F' => "weekday, date and time",
      'R' => "relative",
      's' => "short date and time",
      'S' => "short date and time with seconds",
      _ => "timestamp",
   }
}

/// How long until (or since) `at_ms`, like `in 24 minutes` or `3 hours ago`.
pub fn relative(at_ms: i64, now_ms: i64) -> String {
   let gap = (at_ms - now_ms) / 1000;
   let size = gap.unsigned_abs();
   let (amount, unit) = match size {
      0..60 => (size, "second"),
      60..3600 => (size / 60, "minute"),
      3600..86_400 => (size / 3600, "hour"),
      86_400..2_592_000 => (size / 86_400, "day"),
      2_592_000..31_536_000 => (size / 2_592_000, "month"),
      _ => (size / 31_536_000, "year"),
   };
   let plural = if amount == 1 { "" } else { "s" };
   if gap >= 0 { format!("in {amount} {unit}{plural}") } else { format!("{amount} {unit}{plural} ago") }
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `Fri 11 Dec 2026, 9:29 pm` (or `21:29` on a 24 hour clock) at `offset` minutes east.
pub fn local_text(at_ms: i64, offset: i32, hour24: bool, seconds: bool) -> String {
   let local = at_ms + i64::from(offset) * 60_000;
   let day = local.div_euclid(DAY_MS);
   let of_day = local.rem_euclid(DAY_MS) / 1000;
   let (year, month, date) = civil(day);
   let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
   let clock = match (hour24, seconds) {
      (true, false) => format!("{hour:02}:{minute:02}"),
      (true, true) => format!("{hour:02}:{minute:02}:{second:02}"),
      (false, with) => {
         let twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
         let half = if hour < 12 { "am" } else { "pm" };
         if with { format!("{twelve}:{minute:02}:{second:02} {half}") } else { format!("{twelve}:{minute:02} {half}") }
      },
   };
   format!("{} {date} {} {year}, {clock}", WEEKDAYS[weekday(day) as usize], MONTHS[(month - 1) as usize])
}

/// A mention typed or picked whole, like `<t:1700000000:F>`.
pub fn is_mention(text: &str) -> bool {
   let Some(inner) = text.trim().strip_prefix("<t:").and_then(|rest| rest.strip_suffix('>')) else {
      return false;
   };
   let (seconds, style) = inner.split_once(':').unwrap_or((inner, ""));
   let seconds = seconds.strip_prefix('-').unwrap_or(seconds);
   !seconds.is_empty()
      && seconds.bytes().all(|byte| byte.is_ascii_digit())
      && (style.is_empty() || (style.len() == 1 && "tTdDfFRsS".contains(style)))
}

#[cfg(test)]
mod tests {
   use super::*;

   // Friday 2026-12-18 10:00:00 UTC.
   const NOW: i64 = 1_797_588_000_000;

   #[test]
   fn reads_dates() {
      assert_eq!(days(2026, 12, 18) * DAY_MS + 10 * 3_600_000, NOW);
      assert_eq!(civil(days(2024, 2, 29)), (2024, 2, 29));
      assert_eq!(weekday(days(2026, 12, 18)), 5);
      assert_eq!(sunday(2026, 3, 0), days(2026, 3, 29));
      assert_eq!(sunday(2026, 3, 2), days(2026, 3, 8));
      assert_eq!(sunday(2026, 10, 1), days(2026, 10, 4));
   }

   #[test]
   fn reads_durations() {
      assert_eq!(duration("24m"), Some((1440.0, false)));
      assert_eq!(duration("2 hours"), Some((7200.0, false)));
      assert_eq!(duration("1d 12h"), Some((129_600.0, false)));
      assert_eq!(duration("-1.5h"), Some((-5400.0, false)));
      assert_eq!(duration("90s"), Some((90.0, true)));
      assert_eq!(duration("2 weeks 3 days"), Some((1_468_800.0, false)));
      assert_eq!(duration("soon"), None);
      assert_eq!(duration("5"), None);
      assert_eq!(duration("5 parsecs"), None);
   }

   #[test]
   fn reads_zones_and_clocks() {
      assert_eq!(zone("UTC"), Some(Zone::Fixed(0)));
      assert_eq!(zone("GMT+2"), Some(Zone::Fixed(120)));
      assert_eq!(zone("utc-03:30"), Some(Zone::Fixed(-210)));
      assert_eq!(zone("gmt+0545"), Some(Zone::Fixed(345)));
      assert_eq!(zone("GMT+15"), None);
      assert_eq!(zone("Europe/Berlin"), Some(Zone::Named(60, Summer::Europe)));
      assert_eq!(zone("Mars/Olympus"), None);
      assert_eq!(clock("02:45"), Some((2, 45)));
      assert_eq!(clock("0300"), Some((3, 0)));
      assert_eq!(clock("9"), Some((9, 0)));
      assert_eq!(clock("2:45pm"), Some((14, 45)));
      assert_eq!(clock("12 am"), Some((0, 0)));
      assert_eq!(clock("13pm"), None);
      assert_eq!(clock("24:00"), None);
   }

   #[test]
   fn follows_summer_time() {
      let berlin = Zone::Named(60, Summer::Europe);
      assert_eq!(offset(berlin, NOW), 60);
      assert_eq!(offset(berlin, days(2026, 7, 1) * DAY_MS), 120);
      let new_york = Zone::Named(-300, Summer::America);
      assert_eq!(offset(new_york, NOW), -300);
      assert_eq!(offset(new_york, days(2026, 7, 1) * DAY_MS), -240);
      let sydney = Zone::Named(600, Summer::Australia);
      assert_eq!(offset(sydney, NOW), 660);
      assert_eq!(offset(sydney, days(2026, 7, 1) * DAY_MS), 600);
      let auckland = Zone::Named(720, Summer::NewZealand);
      assert_eq!(offset(auckland, NOW), 780);
   }

   #[test]
   fn offers_a_duration() {
      let utc = |_| 0;
      let rows = rows("24m", NOW, &utc);
      let seconds = NOW / 1000 + 1440;
      assert_eq!(rows, vec![
         Row { seconds, style: 's', note: Some("Today") },
         Row { seconds, style: 'f', note: None },
         Row { seconds, style: 'F', note: None },
         Row { seconds, style: 'R', note: None },
      ]);
      assert_eq!(rows[0].mention(), format!("<t:{seconds}:s>"));
      assert_eq!(super::rows("30s", NOW, &utc)[0].style, 'S');
      assert_eq!(super::rows("1d", NOW, &utc)[0].note, Some("Tomorrow"));
      assert!(super::rows("lunch", NOW, &utc).is_empty());
      assert!(super::rows(&"1h ".repeat(30), NOW, &utc).is_empty());
   }

   #[test]
   fn offers_a_zoned_time() {
      let utc = |_| 0;
      // 15:00 in Berlin is 14:00 UTC, still ahead today.
      let ahead = rows("Europe/Berlin 15:00", NOW, &utc);
      let today = (NOW / DAY_MS * DAY_MS + 14 * 3_600_000) / 1000;
      assert_eq!(ahead[0], Row { seconds: today, style: 't', note: Some("Time only") });
      assert_eq!(ahead.len(), 5);
      assert_eq!(ahead[1].note, Some("Today"));
      // 02:45 UTC has passed, so tomorrow's comes first and today's follows.
      let passed = rows("UTC 02:45", NOW, &utc);
      let tomorrow = (NOW / DAY_MS * DAY_MS + DAY_MS + (2 * 60 + 45) * 60_000) / 1000;
      assert_eq!(passed[0].seconds, tomorrow);
      assert_eq!(passed.len(), 9);
      assert_eq!(passed[1].note, Some("Tomorrow"));
      assert_eq!(passed[5].note, Some("Today"));
      assert_eq!(rows("0300 GMT+2", NOW, &utc)[0].seconds, (NOW / DAY_MS * DAY_MS + DAY_MS + 3_600_000) / 1000);
      assert_eq!(rows("UTC02:45", NOW, &utc)[0].seconds, tomorrow);
      assert_eq!(rows("2:45 pm utc", NOW, &utc)[0].seconds, (NOW / DAY_MS * DAY_MS + (14 * 60 + 45) * 60_000) / 1000);
   }

   #[test]
   fn writes_labels() {
      assert_eq!(local_text(NOW, 660, false, false), "Fri 18 Dec 2026, 9:00 pm");
      assert_eq!(local_text(NOW, 0, true, true), "Fri 18 Dec 2026, 10:00:00");
      assert_eq!(relative(NOW + 1_440_000, NOW), "in 24 minutes");
      assert_eq!(relative(NOW - 3_600_000, NOW), "1 hour ago");
      assert!(is_mention("<t:1797588000:F>"));
      assert!(is_mention("<t:1797588000>"));
      assert!(!is_mention("<t:soon:F>"));
      assert!(!is_mention("24m"));
   }
}
