//! Reading times typed in backticks, and writing a moment the way Discord shows it.

const MONTHS: [&str; 12] = [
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
const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// The formats in the picker, in the original's order.
pub const FORMATS: [&str; 10] = ["", "t", "T", "d", "D", "f", "F", "s", "S", "R"];

const DAY: i64 = 86_400;

fn clock(time: &str) -> Option<(u64, u64, Option<bool>)> {
   let (hour, tail) = time.split_once(':')?;
   if !(1..=2).contains(&hour.len()) || !hour.bytes().all(|byte| byte.is_ascii_digit()) {
      return None;
   }
   let minute = tail.get(..2)?;
   if !minute.bytes().all(|byte| byte.is_ascii_digit()) {
      return None;
   }
   let suffix = &tail[2..];
   let suffix = suffix.strip_prefix(' ').unwrap_or(suffix);
   let half = if suffix.is_empty() {
      None
   } else if suffix.eq_ignore_ascii_case("am") {
      Some(false)
   } else if suffix.eq_ignore_ascii_case("pm") {
      Some(true)
   } else {
      return None;
   };
   Some((hour.parse().ok()?, minute.parse().ok()?, half))
}

fn minutes(hour: u64, minute: u64, half: Option<bool>) -> Option<u64> {
   let hour = match half {
      Some(pm) if hour <= 12 => hour % 12 + if pm { 12 } else { 0 },
      None if hour < 24 || (hour == 24 && minute == 0) => hour,
      _ => return None,
   };
   Some(hour * 60 + minute)
}

/// Resolve a local wall time like JavaScript Date, with the later occurrence
/// also available for shortcuts during a repeated hour. A skipped time moves
/// forward by the size of the offset change.
fn occurrences(local: i64, offset: &impl Fn(i64) -> i64) -> (i64, Option<i64>) {
   let before = local - offset(local - DAY);
   let after = local - offset(local + DAY);
   if before == after {
      return (before, None);
   }
   match (before + offset(before) == local, after + offset(after) == local) {
      (true, true) => (before.min(after), Some(before.max(after))),
      (false, true) => (after, None),
      _ => (before, None),
   }
}

pub fn next(minutes: u64, now_ms: u64, offset: impl Fn(i64) -> i64) -> Option<u64> {
   let now = i64::try_from(now_ms / 1_000).ok()?;
   let local = now + offset(now);
   let today = local - local.rem_euclid(DAY);
   let seconds = i64::try_from(minutes).ok()?.checked_mul(60)?;
   let (first, second) = occurrences(today + seconds, &offset);
   let upcoming = |at| at > now || (at == now && now_ms.is_multiple_of(1_000));
   let at = if upcoming(first) {
      first
   } else if let Some(second) = second.filter(|&at| upcoming(at)) {
      second
   } else {
      // Date.setDate increments the resolved wall date, including any gap adjustment.
      occurrences(first + offset(first) + DAY, &offset).0
   };
   u64::try_from(at).ok()
}

/// Match the original global shortcut pattern. An unmatched backtick can be
/// the opening backtick of the next candidate.
pub fn stamp(text: &str, mut next: impl FnMut(u64) -> Option<u64>) -> Option<String> {
   use std::fmt::Write;

   let mut out = None;
   let mut search = 0;
   let mut copied = 0;
   while let Some(open) = text[search..].find('`').map(|at| search + at) {
      search = open + 1;
      let Some(close) = text[search..].find('`').map(|at| search + at) else {
         break;
      };
      let Some((hour, minute, half)) = clock(&text[search..close]) else {
         continue;
      };
      search = close + 1;
      // V8's legacy date parser ignores out-of-range minutes in this time grammar.
      let minute = if minute < 60 { minute } else { 0 };
      if let Some(at) = minutes(hour, minute, half).and_then(&mut next) {
         let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
         out.push_str(&text[copied..open]);
         let _ = write!(out, "<t:{at}:t>");
         copied = search;
      }
   }
   let mut out = out?;
   out.push_str(&text[copied..]);
   Some(out)
}

/// The timestamp for `at` (in seconds) that Discord draws as `format`.
#[must_use]
pub fn tag(at: i64, format: &str) -> String {
   if format.is_empty() { format!("<t:{at}>") } else { format!("<t:{at}:{format}>") }
}

/// Days since 1970 of a date, by Howard Hinnant's civil calendar sums.
const fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
   era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// A date's year, month and day from days since 1970.
const fn date(days: i64) -> (i64, i64, i64) {
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let of_era = shifted.rem_euclid(146_097);
   let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
   let of_year = of_era - (365 * year + year / 4 - year / 100);
   let part = (5 * of_year + 2) / 153;
   let month = if part < 10 { part + 3 } else { part - 9 };
   let day = of_year - (153 * part + 2) / 5 + 1;
   (year + era * 400 + if month <= 2 { 1 } else { 0 }, month, day)
}

/// Seconds since 1970 of a typed local date and time like `2026-12-18 13:37` or
/// `2026-12-18 1:37pm`, counted as if it were UTC. The date alone means midnight.
#[must_use]
pub fn typed(text: &str) -> Option<i64> {
   let text = text.trim();
   let (day, time) = text.split_once([' ', 'T']).unwrap_or((text, "0:00"));
   let mut parts = day.split('-');
   let year: i64 = parts.next()?.parse().ok().filter(|year| (1970..=9999).contains(year))?;
   let month: i64 = parts.next()?.parse().ok().filter(|month| (1..=12).contains(month))?;
   let number: i64 = parts.next()?.parse().ok().filter(|day| (1..=31).contains(day))?;
   let since = days(year, month, number);
   if parts.next().is_some() || date(since) != (year, month, number) {
      return None;
   }
   let (hour, minute, half) = clock(time.trim())?;
   if minute >= 60 || (half.is_none() && hour >= 24) || (half.is_some() && hour == 0) {
      return None;
   }
   Some(since * DAY + i64::try_from(minutes(hour, minute, half)?).ok()? * 60)
}

/// An empty field follows the current clock. An entered date fixes the instant.
pub enum PickerTime {
   Current,
   Fixed(i64),
   Invalid,
}

impl PickerTime {
   pub fn parse(text: &str, offset: impl Fn(i64) -> i64) -> Self {
      if text.trim().is_empty() {
         Self::Current
      } else if let Some(local) = typed(text) {
         Self::Fixed(occurrences(local, &offset).0)
      } else {
         Self::Invalid
      }
   }

   pub fn resolve(&self, now_ms: u64) -> Option<i64> {
      match *self {
         Self::Current => Some(i64::try_from(now_ms / 1_000).ok()? + i64::from(now_ms % 1_000 >= 500)),
         Self::Fixed(at) => Some(at),
         Self::Invalid => None,
      }
   }
}

#[cfg(test)]
fn picker_time(text: &str, now_ms: u64, offset: impl Fn(i64) -> i64) -> Option<i64> {
   PickerTime::parse(text, offset).resolve(now_ms)
}

pub struct PickerDisplay {
   pub labels: [String; FORMATS.len()],
   pub preview: String,
   pub insert_disabled: bool,
}

pub fn picker_display(at: Option<i64>, format: &str, now_ms: u64, offset: impl Fn(i64) -> i64) -> PickerDisplay {
   let now = i64::try_from(now_ms / 1_000).unwrap_or(0);
   let example = at.unwrap_or(now);
   let local = example + offset(example);
   // Truncate the difference after subtracting now, so a rounded "now"
   // timestamp is still zero whole seconds away.
   let away = example - now - i64::from(example > now && !now_ms.is_multiple_of(1_000));
   let labels = FORMATS.map(|format| shown(local, away, format));
   let selected = FORMATS.iter().position(|&value| value == format).unwrap_or(0);
   PickerDisplay {
      preview: match at {
         Some(at) => format!("{} ({})", labels[selected], tag(at, FORMATS[selected])),
         None => "Enter a valid date and time, for example 2026-12-18 1:37 pm.".to_owned(),
      },
      labels,
      insert_disabled: at.is_none(),
   }
}

fn relative(seconds: i64) -> String {
   let far = seconds.unsigned_abs();
   let (count, unit) = match far {
      0..=59 => (far, "second"),
      60..=3_599 => (far / 60, "minute"),
      3_600..=86_399 => (far / 3_600, "hour"),
      86_400..=2_591_999 => (far / 86_400, "day"),
      2_592_000..=31_535_999 => (far / 2_592_000, "month"),
      _ => (far / 31_536_000, "year"),
   };
   let plural = if count == 1 { "" } else { "s" };
   if seconds < 0 { format!("{count} {unit}{plural} ago") } else { format!("in {count} {unit}{plural}") }
}

/// How Discord shows `local` seconds in `format`, `away` seconds from now.
#[must_use]
pub fn shown(local: i64, away: i64, format: &str) -> String {
   let since = local.div_euclid(86_400);
   let (year, month, day) = date(since);
   let second = local.rem_euclid(86_400);
   let (hour, minute, second) = (second / 3_600, second / 60 % 60, second % 60);
   let hour_12 = (hour + 11) % 12 + 1;
   let period = if hour < 12 { "am" } else { "pm" };
   let time = || format!("{hour_12}:{minute:02} {period}");
   let time_with_seconds = || format!("{hour_12}:{minute:02}:{second:02} {period}");
   let month_name = usize::try_from(month - 1).ok().and_then(|at| MONTHS.get(at)).copied().unwrap_or_default();
   let weekday = usize::try_from(since.rem_euclid(7)).ok().and_then(|at| DAYS.get(at)).copied().unwrap_or_default();
   match format {
      "t" => time(),
      "T" => time_with_seconds(),
      "d" => format!("{day:02}/{month:02}/{year}"),
      "D" => format!("{day} {month_name} {year}"),
      "F" => format!("{weekday}, {day} {month_name} {year} at {}", time()),
      "s" => format!("{day:02}/{month:02}/{year}, {}", time()),
      "S" => format!("{day:02}/{month:02}/{year}, {}", time_with_seconds()),
      "R" => relative(away),
      _ => format!("{day} {month_name} {year} at {}", time()),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn times_in_backticks_become_timestamps() {
      let at = |minutes: u64| Some(1_000 + minutes);
      assert_eq!(stamp("see you `13:37`!", at).as_deref(), Some("see you <t:1817:t>!"));
      assert_eq!(stamp("`1:37 PM` or `9:05am`", at).as_deref(), Some("<t:1817:t> or <t:1545:t>"));
      assert_eq!(stamp("`code` and `25:00`", at), None);
      assert_eq!(stamp("no ticks 13:37", at), None);
      assert_eq!(stamp("`open 13:37", at), None);
   }

   #[test]
   fn unchanged_messages_skip_time_resolution() {
      for text in ["ordinary text", "🎧 `code` and `25:00`", "`13:37 without a closing tick"] {
         assert_eq!(stamp(text, |_| panic!("unexpected timestamp lookup")), None);
      }
      let mut found = Vec::new();
      let result = stamp("🎧 `12:00` then `13:00` and `1:30 pm`", |minutes| {
         found.push(minutes);
         (minutes != 780).then_some(minutes)
      });
      assert_eq!(found, [720, 780, 810]);
      assert_eq!(result.as_deref(), Some("🎧 <t:720:t> then `13:00` and <t:810:t>"));
   }

   #[test]
   fn blank_uses_the_insert_time_and_explicit_input_keeps_the_chosen_instant() {
      let open = 1_797_699_600_499;
      let insert = open + 62_001;
      let current = PickerTime::parse(" ", |_| panic!("blank has no date to convert"));
      assert_eq!(current.resolve(open), Some(1_797_699_600));
      assert_eq!(current.resolve(insert), Some(1_797_699_663));

      let fixed = PickerTime::parse("2026-12-19T17:00", |_| 0);
      assert_eq!(fixed.resolve(open), Some(1_797_699_600));
      assert_eq!(fixed.resolve(insert), fixed.resolve(open));
      assert_eq!(PickerTime::parse("2026-02-29", |_| 0).resolve(insert), None);
   }

   #[test]
   fn relative_preview_accounts_for_milliseconds() {
      let now = 1_797_699_600_500;
      let current = PickerTime::Current.resolve(now);
      let preview = |at| picker_display(at, "R", now, |_| 0).preview;
      assert_eq!(preview(current), "in 0 seconds (<t:1797699601:R>)");
      assert_eq!(preview(Some(1_797_699_660)), "in 59 seconds (<t:1797699660:R>)");
   }

   #[test]
   fn next_shortcut_uses_the_second_occurrence_when_the_clock_repeats() {
      // New York, 1:30 am occurs once at 05:30 UTC and again at 06:30 UTC.
      let transition = 1_793_512_800;
      let offset = |at| if at < transition { -14_400 } else { -18_000 };
      let earlier = 1_793_511_000;
      let later = 1_793_514_600;
      let next_at = |now_ms| next(90, now_ms, offset);
      assert_eq!(next_at(earlier * 1_000), Some(earlier));
      assert_eq!(next_at(earlier * 1_000 + 1), Some(later));
      assert_eq!(next_at(later * 1_000), Some(later));
      assert_eq!(next_at(later * 1_000 + 1), Some(later + 86_400));
      assert_eq!(picker_time("2026-11-01 1:30 am", later * 1_000, offset), Some(earlier.cast_signed()));
   }

   #[test]
   fn ordinary_local_time_needs_only_two_offset_probes() {
      let calls = std::cell::Cell::new(0);
      let offset = |_| {
         calls.set(calls.get() + 1);
         28_800
      };
      let time = PickerTime::parse("1970-01-01T00:00", offset);
      assert_eq!(time.resolve(0), Some(-28_800));
      assert_eq!(time.resolve(500), Some(-28_800));
      assert_eq!(calls.get(), 2);
      assert_eq!(next(0, 0, offset), Some(57_600));
   }

   #[test]
   fn typed_dates_read_back_the_same() {
      for text in ["1970-01-01 00:00", "2000-02-29 23:59", "2026-12-18 13:37", "2100-03-01 06:00"] {
         assert!(typed(text).is_some(), "{text}");
      }
      assert_eq!(typed("2026-12-18"), typed("2026-12-18 0:00"));
      assert_eq!(typed("2026-12-18 1:37pm"), typed("2026-12-18T13:37"));
      assert_eq!(typed("2026-02-30 10:00"), None);
      assert_eq!(typed("tomorrow"), None);
   }

   #[test]
   fn every_format_previews_in_halocord_style() {
      let local = typed("2026-12-18 13:37").unwrap() + 5;
      assert_eq!(FORMATS.map(|format| shown(local, 0, format)), [
         "18 December 2026 at 1:37 pm",
         "1:37 pm",
         "1:37:05 pm",
         "18/12/2026",
         "18 December 2026",
         "18 December 2026 at 1:37 pm",
         "Friday, 18 December 2026 at 1:37 pm",
         "18/12/2026, 1:37 pm",
         "18/12/2026, 1:37:05 pm",
         "in 0 seconds",
      ]);
      assert_eq!(shown(0, 0, "t"), "12:00 am");
      assert_eq!(shown(43_200, 0, "T"), "12:00:00 pm");
      assert_eq!(shown(local, 7_300, "R"), "in 2 hours");
      assert_eq!(shown(local, -60, "R"), "1 minute ago");
   }

   #[test]
   fn tags_carry_the_format() {
      assert_eq!(tag(12, ""), "<t:12>");
      assert_eq!(tag(12, "R"), "<t:12:R>");
   }
}

#[cfg(test)]
#[path = "../tests/behaviour.rs"]
mod behaviour;
