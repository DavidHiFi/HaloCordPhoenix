//! Reading when a message should go out, showing that time back, and the queue's rules.

pub const SECOND: u64 = 1000;
pub const MINUTE: u64 = 60 * SECOND;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;
/// Discord's own start of time, which message nonces count from.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;
/// The longest message Discord takes without Nitro.
pub const LIMIT: usize = 2000;
/// Characters of a message the list shows.
const SHOWN: usize = 200;
/// How far ahead a message may be scheduled.
const FURTHEST: u64 = 366 * DAY;

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
   pub id:      u64,
   pub channel: u64,
   pub guild:   Option<u64>,
   pub content: String,
   /// Milliseconds since the Unix epoch.
   pub at:      u64,
   /// Waiting for the user: missed while Discord was closed, or refused by Discord.
   pub held:    bool,
   /// Failed sends so far.
   pub tries:   u32,
   /// The request Discord was about to send, with its reply, files and stickers. Empty for a
   /// message from a command.
   pub body:    String,
   /// The copy shown in the chat, 0 for none.
   pub phantom: u64,
   /// Emojis put on that copy, as they stand in a request's path.
   pub reactions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
   pub hour:   u32,
   pub minute: u32,
}

/// Days since 1970-01-01, by Howard Hinnant's civil calendar method.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let year_of_era = year - era * 400;
   let month = i64::from(month);
   let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
   let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
   era * 146_097 + day_of_era - 719_468
}

/// The date `days` after 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let day_of_era = shifted - era * 146_097;
   let year_of_era =
      (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_index = (5 * day_of_year + 2) / 153;
   let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
   let month = (if month_index < 10 { month_index + 3 } else { month_index - 9 }) as u32;
   let year = year_of_era + era * 400 + i64::from(month <= 2);
   (year, month, day)
}

/// 0 is Monday.
pub fn weekday(days: i64) -> u32 {
   (days + 3).rem_euclid(7) as u32
}

fn digits(text: &str) -> Option<u32> {
   if text.is_empty() || text.len() > 4 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
      return None;
   }
   text.parse().ok()
}

/// `21:30`, `9:30pm`, `9pm`, `noon` or `midnight`. A bare number is no clock, it is minutes.
pub fn clock(text: &str) -> Option<Clock> {
   let text = text.trim().to_ascii_lowercase();
   match text.as_str() {
      "noon" | "midday" => return Some(Clock { hour: 12, minute: 0 }),
      "midnight" => return Some(Clock { hour: 0, minute: 0 }),
      _ => {},
   }
   let (body, pm) = if let Some(rest) = text.strip_suffix("am") {
      (rest.trim_end(), Some(false))
   } else if let Some(rest) = text.strip_suffix("pm") {
      (rest.trim_end(), Some(true))
   } else {
      (text.as_str(), None)
   };
   let (hour, minute) = match body.split_once(':').or_else(|| body.split_once('.')) {
      Some((hour, minute)) if minute.len() == 2 => (digits(hour)?, digits(minute)?),
      Some(_) => return None,
      None if pm.is_some() => (digits(body)?, 0),
      None => return None,
   };
   if minute > 59 {
      return None;
   }
   let hour = match pm {
      Some(pm) => {
         if !(1..=12).contains(&hour) {
            return None;
         }
         hour % 12 + if pm { 12 } else { 0 }
      },
      None if hour <= 23 => hour,
      None => return None,
   };
   Some(Clock { hour, minute })
}

/// `10m`, `1h30m`, `2 hours`, `in 5 minutes`, or a bare number of minutes.
pub fn duration(text: &str) -> Option<u64> {
   let lower = text.trim().to_ascii_lowercase();
   let text = lower.strip_prefix("in ").unwrap_or(&lower).trim();
   if text.is_empty() {
      return None;
   }
   if let Some(minutes) = digits(text) {
      return Some(u64::from(minutes) * MINUTE);
   }
   let mut total = 0u64;
   let mut rest = text;
   while !rest.is_empty() {
      let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
      if end == 0 {
         return None;
      }
      let number: u64 = rest[..end].parse().ok()?;
      rest = rest[end..].trim_start();
      let unit_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
      let size = match &rest[..unit_end] {
         "s" | "sec" | "secs" | "second" | "seconds" => SECOND,
         "m" | "min" | "mins" | "minute" | "minutes" => MINUTE,
         "h" | "hr" | "hrs" | "hour" | "hours" => HOUR,
         "d" | "day" | "days" => DAY,
         "w" | "wk" | "wks" | "week" | "weeks" => 7 * DAY,
         _ => return None,
      };
      total = total.checked_add(number.checked_mul(size)?)?;
      rest = rest[unit_end..].trim_start_matches([' ', ',']);
      if let Some(after) = rest.strip_prefix("and ") {
         rest = after.trim_start();
      }
   }
   Some(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
   Today,
   Tomorrow,
   Weekday(u32),
   Date { year: Option<i64>, month: u32, day: u32 },
}

fn weekday_name(token: &str) -> Option<u32> {
   let index = match token {
      "mon" | "monday" => 0,
      "tue" | "tues" | "tuesday" => 1,
      "wed" | "weds" | "wednesday" => 2,
      "thu" | "thur" | "thurs" | "thursday" => 3,
      "fri" | "friday" => 4,
      "sat" | "saturday" => 5,
      "sun" | "sunday" => 6,
      _ => return None,
   };
   Some(index)
}

/// `2026-12-25`, or `25/12` and `25/12/2026` with the day first (or the month first).
fn date(token: &str, day_first: bool) -> Option<Day> {
   let parts: Vec<&str> = token.split(['-', '/']).collect();
   let (year, month, day) = if token.contains('-') {
      let [year, month, day] = parts.as_slice() else {
         return None;
      };
      if year.len() != 4 {
         return None;
      }
      (Some(i64::from(digits(year)?)), digits(month)?, digits(day)?)
   } else {
      let (first, second, year) = match parts.as_slice() {
         [first, second] => (*first, *second, None),
         [first, second, year] => {
            let year = i64::from(digits(year)?);
            (*first, *second, Some(if year < 100 { year + 2000 } else { year }))
         },
         _ => return None,
      };
      let (first, second) = (digits(first)?, digits(second)?);
      if day_first { (year, second, first) } else { (year, first, second) }
   };
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   Some(Day::Date { year, month, day })
}

/// Splits `2026-12-25T09:00` and `9 pm` into the pieces `when` reads.
fn tokens(text: &str) -> Vec<String> {
   let lower = text.trim().to_ascii_lowercase().replace(['@', ','], " ");
   let mut out: Vec<String> = Vec::new();
   for word in lower.split_whitespace() {
      if matches!(word, "am" | "pm")
         && let Some(last) = out.last_mut()
      {
         last.push_str(word);
         continue;
      }
      if let Some((day, time)) = word.split_once('t')
         && day.contains('-')
         && time.contains(':')
      {
         out.push(day.to_owned());
         out.push(time.to_owned());
         continue;
      }
      out.push(word.to_owned());
   }
   out
}

pub struct Rules {
   /// The time a day without a time means.
   pub default_clock: Clock,
   /// `25/12` is the 25th of December rather than month 25.
   pub day_first:     bool,
}

/// When `text` asks for, in milliseconds since the Unix epoch. `offset` gives the seconds the
/// local clock is ahead of UTC at a moment, so daylight saving is counted.
pub fn when(text: &str, now: u64, rules: &Rules, offset: impl Fn(u64) -> i32) -> Result<u64, String> {
   let at = if let Some(wait) = duration(text) {
      if wait == 0 {
         return Err("Pick a time after now".to_owned());
      }
      now.saturating_add(wait)
   } else {
      let mut day = None;
      let mut time = None;
      for token in tokens(text) {
         let token = token.as_str();
         if matches!(token, "in" | "at" | "on" | "next" | "this") {
            continue;
         }
         let found_day = match token {
            "today" | "tonight" => Some(Day::Today),
            "tomorrow" | "tmr" | "tmrw" | "tomorow" => Some(Day::Tomorrow),
            _ => weekday_name(token).map(Day::Weekday).or_else(|| date(token, rules.day_first)),
         };
         if let Some(found) = found_day {
            if day.replace(found).is_some() {
               return Err("That names two days".to_owned());
            }
         } else if let Some(found) = clock(token) {
            if time.replace(found).is_some() {
               return Err("That names two times".to_owned());
            }
         } else {
            return Err(format!("I can't read \"{token}\" as a time"));
         }
      }
      if day.is_none() && time.is_none() {
         return Err("Say when, like 10m, 1h30m, 9:30pm or tomorrow 9am".to_owned());
      }
      local(day, time.unwrap_or(rules.default_clock), now, &offset)?
   };
   if at <= now {
      return Err("That time has already passed".to_owned());
   }
   if at - now > FURTHEST {
      return Err("That's more than a year away".to_owned());
   }
   Ok(at)
}

fn shift(local_ms: i64, offset: &impl Fn(u64) -> i32, near: u64) -> u64 {
   let guess = local_ms - i64::from(offset(near)) * 1000;
   let settled = local_ms - i64::from(offset(guess.max(0) as u64)) * 1000;
   settled.max(0) as u64
}

fn local(day: Option<Day>, time: Clock, now: u64, offset: &impl Fn(u64) -> i32) -> Result<u64, String> {
   let local_now = now as i64 + i64::from(offset(now)) * 1000;
   let today = local_now.div_euclid(DAY as i64);
   let at_day = |days: i64| {
      let local_ms = days * DAY as i64 + i64::from(time.hour * 60 + time.minute) * MINUTE as i64;
      shift(local_ms, offset, now)
   };
   let at = match day {
      None | Some(Day::Today) => {
         let at = at_day(today);
         if day.is_none() && at <= now { at_day(today + 1) } else { at }
      },
      Some(Day::Tomorrow) => at_day(today + 1),
      Some(Day::Weekday(wanted)) => {
         let ahead = i64::from((wanted + 7 - weekday(today)) % 7);
         let at = at_day(today + ahead);
         if at <= now { at_day(today + ahead + 7) } else { at }
      },
      Some(Day::Date { year, month, day }) => {
         let this_year = civil_from_days(today).0;
         let days = |year: i64| {
            let days = days_from_civil(year, month, day);
            (civil_from_days(days) == (year, month, day)).then_some(days)
         };
         let found = days(year.unwrap_or(this_year)).ok_or("That date isn't on the calendar")?;
         let at = at_day(found);
         match year {
            None if at <= now => at_day(days(this_year + 1).ok_or("That date isn't on the calendar")?),
            _ => at,
         }
      },
   };
   Ok(at)
}

fn clock_text(minutes: u64) -> String {
   let (hour, minute) = (minutes / 60, minutes % 60);
   let twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
   let half = if hour < 12 { "am" } else { "pm" };
   format!("{twelve}:{minute:02} {half}")
}

/// `today at 9:30 pm`, `tomorrow at 9:00 am`, `Friday at 8:00 am` or `Fri 25 Dec at 9:00 am`.
pub fn describe(at: u64, now: u64, offset: impl Fn(u64) -> i32) -> String {
   let local_at = at as i64 + i64::from(offset(at)) * 1000;
   let local_now = now as i64 + i64::from(offset(now)) * 1000;
   let (day_at, day_now) = (local_at.div_euclid(DAY as i64), local_now.div_euclid(DAY as i64));
   let clock = clock_text((local_at.rem_euclid(DAY as i64) as u64) / MINUTE);
   let ahead = day_at - day_now;
   let day = match ahead {
      0 => "today".to_owned(),
      1 => "tomorrow".to_owned(),
      -1 => "yesterday".to_owned(),
      2..=6 => WEEKDAYS[weekday(day_at) as usize].to_owned(),
      _ => {
         let (year, month, date) = civil_from_days(day_at);
         let short = &WEEKDAYS[weekday(day_at) as usize][..3];
         let month = MONTHS[(month - 1) as usize];
         if year == civil_from_days(day_now).0 {
            format!("{short} {date} {month}")
         } else {
            format!("{short} {date} {month} {year}")
         }
      },
   };
   format!("{day} at {clock}")
}

/// `45 sec`, `5 min`, `1 hr 5 min` or `2 days 3 hr`.
pub fn span(ms: u64) -> String {
   if ms < MINUTE {
      return format!("{} sec", ms.div_ceil(SECOND).max(1));
   }
   let minutes = ms.div_ceil(MINUTE);
   let (days, hours, minutes) = (minutes / (24 * 60), minutes / 60 % 24, minutes % 60);
   let plural = |count: u64, word: &str| {
      if count == 1 { format!("1 {word}") } else { format!("{count} {word}s") }
   };
   match (days, hours, minutes) {
      (0, 0, minutes) => format!("{minutes} min"),
      (0, hours, 0) => format!("{hours} hr"),
      (0, hours, minutes) => format!("{hours} hr {minutes} min"),
      (days, 0, _) => plural(days, "day"),
      (days, hours, _) => format!("{} {hours} hr", plural(days, "day")),
   }
}

/// Whether `channel` already has `max` messages set for the minute `at` falls in.
pub fn crowded(entries: &[Entry], channel: u64, at: u64, max: usize, skip: Option<u64>) -> bool {
   let start = at / MINUTE * MINUTE;
   entries
      .iter()
      .filter(|entry| Some(entry.id) != skip)
      .filter(|entry| entry.channel == channel && (start..start + MINUTE).contains(&entry.at))
      .count()
      >= max
}

/// The ids of messages to send now, oldest first.
pub fn due(entries: &[Entry], now: u64) -> Vec<u64> {
   entries
      .iter()
      .filter(|entry| !entry.held && entry.at <= now)
      .map(|entry| entry.id)
      .collect()
}

/// A new id after every id in use.
pub fn next_id(entries: &[Entry], now: u64) -> u64 {
   entries.iter().map(|entry| entry.id + 1).max().unwrap_or(0).max(now)
}

/// Puts `entry` in time order.
pub fn add(entries: &mut Vec<Entry>, entry: Entry) {
   entries.push(entry);
   entries.sort_by_key(|entry| entry.at);
}

/// The list number someone typed, like `3` or `#3`, as an index.
pub fn number(text: &str, len: usize) -> Option<usize> {
   let number = digits(text.trim().trim_start_matches('#'))? as usize;
   number.checked_sub(1).filter(|&index| index < len)
}

pub fn length(text: &str) -> usize {
   text.chars().count()
}

/// One line of the message, cut to `max` characters.
pub fn preview(content: &str, max: usize) -> String {
   let flat = content.split_whitespace().collect::<Vec<_>>().join(" ");
   if length(&flat) <= max {
      return flat;
   }
   let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
   format!("{}…", cut.trim_end())
}

pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The body for posting `content`; `silent` sends it without a ping sound, like `@silent`.
pub fn body(content: &str, now: u64, silent: bool) -> String {
   let nonce = now.saturating_sub(DISCORD_EPOCH) << 22;
   let flags = if silent { ",\"flags\":4096" } else { "" };
   format!("{{\"content\":{},\"nonce\":\"{nonce}\"{flags}}}", quote(content))
}

/// How long is left, like the original's ` (1d 3h remaining)`, or nothing once it is due.
pub fn remaining(at: u64, now: u64) -> String {
   if at <= now {
      return String::new();
   }
   let minutes = (at - now) / MINUTE;
   let hours = minutes / 60;
   let days = hours / 24;
   if days > 0 {
      format!(" ({days}d {}h remaining)", hours % 24)
   } else if hours > 0 {
      format!(" ({hours}h {}m remaining)", minutes % 60)
   } else {
      format!(" ({minutes}m remaining)")
   }
}

/// The delay typed in the window, in milliseconds. A bare number is minutes.
pub fn delay(text: &str) -> Option<u64> {
   let text = text.trim();
   let ms = match text.parse::<u64>() {
      Ok(minutes) => minutes.checked_mul(MINUTE)?,
      Err(_) => duration(text)?,
   };
   (ms >= MINUTE).then_some(ms)
}

/// The start of a message for the list, cut as the original does.
pub fn shown(content: &str) -> String {
   if length(content) <= SHOWN {
      return content.to_owned();
   }
   format!("{}...", content.chars().take(SHOWN).collect::<String>())
}

/// The emoji in a reaction request's path, like `/channels/1/messages/2/reactions/%F0/@me`.
pub fn reaction(path: &str) -> Option<&str> {
   let emoji = path.split_once("/reactions/")?.1.split(['/', '?']).next()?;
   (!emoji.is_empty()).then_some(emoji)
}

/// The presets setting, like `5m, 1h, tomorrow 9am`, as separate entries.
pub fn presets(text: &str) -> Vec<String> {
   text.split([',', ';', '\n'])
      .map(str::trim)
      .filter(|preset| !preset.is_empty())
      .map(str::to_owned)
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn says_what_is_left() {
      assert_eq!(remaining(5, 5), "");
      assert_eq!(remaining(5 * MINUTE, 0), " (5m remaining)");
      assert_eq!(remaining(HOUR + MINUTE, 0), " (1h 1m remaining)");
      assert_eq!(remaining(DAY + 3 * HOUR, 0), " (1d 3h remaining)");
   }

   #[test]
   fn reads_a_delay() {
      assert_eq!(delay("5"), Some(5 * MINUTE));
      assert_eq!(delay(" 1h30m "), Some(90 * MINUTE));
      assert_eq!(delay("0"), None);
      assert_eq!(delay("30s"), None);
      assert_eq!(delay("soon"), None);
   }

   #[test]
   fn cuts_and_finds() {
      assert_eq!(shown("hi"), "hi");
      assert_eq!(shown(&"a".repeat(201)).len(), 203);
      let path = "/channels/1/messages/2/reactions/ok%3A5/@me?location=Message";
      assert_eq!(reaction(path), Some("ok%3A5"));
      assert_eq!(reaction("/channels/1/messages/2"), None);
   }

   /// Sydney in December.
   const SUMMER: i32 = 11 * 3600;

   fn rules() -> Rules {
      Rules { default_clock: Clock { hour: 9, minute: 0 }, day_first: true }
   }

   /// 2026-12-11 (a Friday) at 9:00 pm in Sydney.
   fn now() -> u64 {
      days_from_civil(2026, 12, 11) as u64 * DAY + 10 * HOUR
   }

   fn at(text: &str) -> Result<u64, String> {
      when(text, now(), &rules(), |_| SUMMER)
   }

   fn utc(year: i64, month: u32, day: u32, hour: u64, minute: u64) -> u64 {
      days_from_civil(year, month, day) as u64 * DAY + hour * HOUR + minute * MINUTE
   }

   #[test]
   fn counts_days() {
      assert_eq!(days_from_civil(1970, 1, 1), 0);
      assert_eq!(days_from_civil(2000, 3, 1), 11_017);
      for days in [-1000, 0, 11_017, 20_433, 60_000] {
         let (year, month, day) = civil_from_days(days);
         assert_eq!(days_from_civil(year, month, day), days);
      }
      assert_eq!(weekday(0), 3);
      assert_eq!(weekday(days_from_civil(2026, 12, 11)), 4);
   }

   #[test]
   fn reads_clocks() {
      assert_eq!(clock("21:30"), Some(Clock { hour: 21, minute: 30 }));
      assert_eq!(clock("9:30pm"), Some(Clock { hour: 21, minute: 30 }));
      assert_eq!(clock("12am"), Some(Clock { hour: 0, minute: 0 }));
      assert_eq!(clock("12pm"), Some(Clock { hour: 12, minute: 0 }));
      assert_eq!(clock("noon"), Some(Clock { hour: 12, minute: 0 }));
      assert_eq!(clock("9"), None);
      assert_eq!(clock("13pm"), None);
      assert_eq!(clock("24:00"), None);
      assert_eq!(clock("9:5"), None);
   }

   #[test]
   fn reads_waits() {
      assert_eq!(duration("10"), Some(10 * MINUTE));
      assert_eq!(duration("1h30m"), Some(90 * MINUTE));
      assert_eq!(duration("in 5 minutes"), Some(5 * MINUTE));
      assert_eq!(duration("2 days, 3 hours"), Some(2 * DAY + 3 * HOUR));
      assert_eq!(duration("1 hour and 15 min"), Some(75 * MINUTE));
      assert_eq!(duration("45s"), Some(45 * SECOND));
      assert_eq!(duration("9pm"), None);
      assert_eq!(duration("soon"), None);
   }

   #[test]
   fn reads_times() {
      assert_eq!(at("10m"), Ok(now() + 10 * MINUTE));
      assert_eq!(at("9:30pm"), Ok(now() + 30 * MINUTE));
      assert_eq!(at("9 pm"), Ok(now() + DAY));
      assert_eq!(at("tomorrow"), Ok(utc(2026, 12, 11, 22, 0)));
      assert_eq!(at("tomorrow@7:15am"), Ok(utc(2026, 12, 11, 20, 15)));
      assert_eq!(at("9:30"), Ok(utc(2026, 12, 11, 22, 30)));
      assert_eq!(at("fri 10pm"), Ok(now() + HOUR));
      assert_eq!(at("fri 8am"), Ok(utc(2026, 12, 17, 21, 0)));
      assert_eq!(at("2026-12-25 9:00"), Ok(utc(2026, 12, 24, 22, 0)));
      assert_eq!(at("2026-12-25T09:00"), Ok(utc(2026, 12, 24, 22, 0)));
      assert_eq!(at("25/12 9am"), Ok(utc(2026, 12, 24, 22, 0)));
      assert_eq!(at("1/1"), Ok(utc(2026, 12, 31, 22, 0)));
      assert!(at("2020-01-01").is_err());
      assert!(at("31/2").is_err());
      assert!(at("0m").is_err());
      assert!(at("today 9am").is_err());
      assert!(at("tomorrow friday").is_err());
      assert!(at("whenever").is_err());
      assert!(at("400 days").is_err());
   }

   #[test]
   fn follows_daylight_saving() {
      // Sydney goes back an hour on 2027-04-04, so a time after it is 10 hours ahead.
      let switch = utc(2027, 4, 3, 16, 0);
      let offset = |at: u64| if at < switch { SUMMER } else { 10 * 3600 };
      let got = when("2027-04-10 9am", now(), &rules(), offset);
      assert_eq!(got, Ok(utc(2027, 4, 9, 23, 0)));
   }

   #[test]
   fn describes_times() {
      let offset = |_| SUMMER;
      assert_eq!(describe(now() + 30 * MINUTE, now(), offset), "today at 9:30 pm");
      assert_eq!(describe(utc(2026, 12, 11, 22, 0), now(), offset), "tomorrow at 9:00 am");
      assert_eq!(describe(utc(2026, 12, 14, 1, 0), now(), offset), "Monday at 12:00 pm");
      assert_eq!(describe(utc(2026, 12, 24, 22, 0), now(), offset), "Fri 25 Dec at 9:00 am");
      assert_eq!(describe(utc(2027, 2, 1, 0, 5), now(), offset), "Mon 1 Feb 2027 at 11:05 am");
      assert_eq!(span(45 * SECOND), "45 sec");
      assert_eq!(span(5 * MINUTE), "5 min");
      assert_eq!(span(HOUR + 5 * MINUTE), "1 hr 5 min");
      assert_eq!(span(2 * HOUR), "2 hr");
      assert_eq!(span(2 * DAY + 3 * HOUR), "2 days 3 hr");
      assert_eq!(span(DAY + 10 * MINUTE), "1 day");
   }

   fn entry(id: u64, channel: u64, at: u64) -> Entry {
      Entry { id, channel, content: format!("message {id}"), at, ..Entry::default() }
   }

   #[test]
   fn keeps_the_queue() {
      let mut entries = Vec::new();
      add(&mut entries, entry(1, 7, 5 * MINUTE + 10));
      add(&mut entries, entry(2, 7, 5 * MINUTE + 50));
      add(&mut entries, entry(3, 8, MINUTE));
      assert_eq!(entries.iter().map(|entry| entry.id).collect::<Vec<_>>(), [3, 1, 2]);
      assert!(crowded(&entries, 7, 5 * MINUTE + 30, 2, None));
      assert!(!crowded(&entries, 7, 5 * MINUTE + 30, 2, Some(1)));
      assert!(!crowded(&entries, 7, 6 * MINUTE, 2, None));
      entries[1].held = true;
      assert_eq!(due(&entries, 5 * MINUTE + 50), [3, 2]);
      assert_eq!(next_id(&entries, 0), 4);
      assert_eq!(next_id(&entries, 100), 100);
      assert_eq!(number("#2", 3), Some(1));
      assert_eq!(number("4", 3), None);
      assert_eq!(number("0", 3), None);
   }

   #[test]
   fn writes_text() {
      assert_eq!(preview("hello\n  there", 20), "hello there");
      assert_eq!(preview("a long message here", 8), "a long…");
      assert_eq!(quote("say \"hi\"\n"), "\"say \\\"hi\\\"\\n\"");
      let posted = body("hi", DISCORD_EPOCH + 1, true);
      assert_eq!(posted, "{\"content\":\"hi\",\"nonce\":\"4194304\",\"flags\":4096}");
      assert_eq!(presets("5m, 1h;\ntomorrow 9am,,"), ["5m", "1h", "tomorrow 9am"]);
   }
}
