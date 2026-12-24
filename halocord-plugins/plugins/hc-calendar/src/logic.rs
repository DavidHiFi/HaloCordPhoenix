//! Dates, the month grid, notes and reminders, with no Sunbird calls, so it tests on the host.

use std::fmt::Write as _;

/// A day as year, month (1 to 12) and day (1 to 31).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
   pub year:  i32,
   pub month: u32,
   pub day:   u32,
}

/// How often a note comes back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
   #[default]
   Never,
   Daily,
   Weekly,
   Monthly,
   Yearly,
}

impl Repeat {
   pub const ALL: [(Self, &'static str, &'static str); 5] = [
      (Self::Never, "none", "Does not repeat"),
      (Self::Daily, "daily", "Daily"),
      (Self::Weekly, "weekly", "Weekly"),
      (Self::Monthly, "monthly", "Monthly"),
      (Self::Yearly, "yearly", "Yearly"),
   ];

   #[must_use]
   pub fn read(name: &str) -> Self {
      Self::ALL.iter().find(|row| row.1 == name).map_or(Self::Never, |row| row.0)
   }

   #[must_use]
   pub fn name(self) -> &'static str {
      Self::ALL.iter().find(|row| row.0 == self).map_or("none", |row| row.1)
   }
}

/// A category's saved name, its label and its colour.
pub const CATEGORIES: [(&str, &str, u32); 7] = [
   ("personal", "Personal", 0x58_65F2),
   ("work", "Work", 0x23_A55A),
   ("event", "Event", 0xF5_9E0B),
   ("reminder", "Reminder", 0xF2_3F43),
   ("birthday", "Birthday", 0xEB_459E),
   ("google", "Google", 0x42_85F4),
   ("other", "Other", 0x94_9BA4),
];

pub const COLORS: [(u32, &str); 9] = [
   (0x58_65F2, "Blurple"),
   (0x23_A55A, "Green"),
   (0xF5_9E0B, "Amber"),
   (0xF2_3F43, "Red"),
   (0xEB_459E, "Pink"),
   (0xA8_55F7, "Purple"),
   (0x06_B6D4, "Cyan"),
   (0x42_85F4, "Blue"),
   (0x94_9BA4, "Grey"),
];

/// The time a note without one counts as having, wherever a time is needed.
pub const MORNING: u32 = 9 * 60;

/// The label and colour of a category, or those of Personal.
#[must_use]
pub fn category(name: &str) -> (&'static str, u32) {
   let row = CATEGORIES.iter().find(|row| row.0 == name).unwrap_or(&CATEGORIES[0]);
   (row.1, row.2)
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
   /// The last day the note comes up on that it has reminded about.
   pub reminded: Option<Day>,
   pub category: String,
   pub color:    u32,
   /// The letter of the Discord timestamp the note copies.
   pub format:   char,
   pub repeat:   Repeat,
   pub location: String,
   /// Read from Google Calendar, so it cannot be edited here.
   pub google:   bool,
}

impl Note {
   /// Whether the note comes up on `day`. A repeat on a day a month does not have lands on that
   /// month's last day.
   #[must_use]
   pub fn on(&self, day: Day) -> bool {
      if day <= self.day {
         return day == self.day;
      }
      let same_date = day.day == self.day.day.min(month_length(day.year, day.month));
      match self.repeat {
         Repeat::Never => false,
         Repeat::Daily => true,
         Repeat::Weekly => weekday(day) == weekday(self.day),
         Repeat::Monthly => same_date,
         Repeat::Yearly => day.month == self.day.month && same_date,
      }
   }

   /// Whether a search for `query` (in lower case) finds the note.
   #[must_use]
   pub fn found(&self, query: &str) -> bool {
      self.text.to_lowercase().contains(query)
         || self.location.to_lowercase().contains(query)
         || date_text(self.day).contains(query)
         || long_date(self.day).to_lowercase().contains(query)
         || category(&self.category).0.to_lowercase().contains(query)
   }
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

/// The month's grid, week by week: each week's ISO number and its seven days, which run over into
/// the months beside it.
#[must_use]
pub fn grid(year: i32, month: u32, monday_first: bool) -> Vec<(u32, [Day; 7])> {
   let first = Day {
      year,
      month,
      day: 1,
   };
   let lead = if monday_first { weekday(first) } else { (weekday(first) + 1) % 7 };
   let start = days_from(first);
   let end = start + i64::from(month_length(year, month));
   let mut weeks = Vec::new();
   let mut at = start - i64::from(lead);
   while at < end {
      let mut next = at;
      let cells = [(); 7].map(|()| {
         let day = day_at(next);
         next += 1;
         day
      });
      // A week's Thursday names its ISO week, counted from Monday.
      let thursday = at + if monday_first { 3 } else { 4 };
      weeks.push((iso_week(day_at(thursday)), cells));
      at += 7;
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

/// The day on which `note` comes up that a reminder is due for at `now` unix seconds.
#[must_use]
pub fn due(note: &Note, now: i64, offset: i32) -> Option<Day> {
   let before = i64::from(note.remind?) * 60;
   let today = (now + i64::from(offset)).div_euclid(86_400);
   // Reminders more than a day late stay quiet, so an old calendar does not flood in.
   (today - 1..=today + 1).rev().map(day_at).find(|day| {
      let at = unix(*day, note.time.unwrap_or(MORNING), offset);
      note.on(*day)
         && note.reminded.is_none_or(|last| last < *day)
         && now >= at - before
         && now < at + 86_400
   })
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

fn number(value: Option<u32>) -> String {
   value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn hex(color: u32) -> String {
   format!("\"#{color:06x}\"")
}

/// `#rrggbb` as a number.
#[must_use]
pub fn read_color(text: &str) -> Option<u32> {
   let digits = text.strip_prefix('#')?;
   (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok())?
}

/// The notes as the JSON list storage keeps.
#[must_use]
pub fn save(notes: &[Note]) -> String {
   let rows: Vec<String> = notes
      .iter()
      .map(|note| {
         let last = note.reminded.map_or_else(|| "null".to_owned(), |day| quote(&date_text(day)));
         format!(
            "{{\"id\":\"{}\",\"date\":\"{}\",\"time\":{},\"text\":{},\"remind\":{},\"reminded\":{},\
             \"remindedOn\":{last},\"category\":{},\"color\":{},\"format\":{},\"repeat\":\"{}\",\
             \"location\":{}}}",
            note.id,
            date_text(note.day),
            number(note.time),
            quote(&note.text),
            number(note.remind),
            note.reminded.is_some(),
            quote(&note.category),
            hex(note.color),
            quote(&note.format.to_string()),
            note.repeat.name(),
            quote(&note.location),
         )
      })
      .collect();
   format!("[{}]", rows.join(","))
}

/// The notes as TestCord's Calendar exports them, days by date. `moment` turns a day and a time
/// into unix seconds.
#[must_use]
pub fn export(notes: &[Note], moment: impl Fn(Day, u32) -> i64) -> String {
   let mut days: Vec<(Day, Vec<String>)> = Vec::new();
   let mut sorted: Vec<&Note> = notes.iter().collect();
   sorted.sort_by_key(|note| (note.day, note.time, note.id));
   for note in sorted {
      let mut row = format!(
         "    {{\"id\": \"{}\", \"text\": {}, \"timestamp\": {}, \"format\": {}, \"color\": {}, \
          \"category\": {}, \"recurring\": \"{}\"",
         note.id,
         quote(&note.text),
         moment(note.day, note.time.unwrap_or(MORNING)) * 1000,
         quote(&note.format.to_string()),
         hex(note.color),
         quote(&note.category),
         note.repeat.name(),
      );
      if let Some(remind) = note.remind {
         let _ = write!(row, ", \"reminderMinutes\": {remind}");
      }
      if note.time.is_none() {
         row.push_str(", \"allDay\": true");
      }
      if !note.location.is_empty() {
         let _ = write!(row, ", \"googleLocation\": {}", quote(&note.location));
      }
      row.push('}');
      match days.last_mut() {
         Some((day, rows)) if *day == note.day => rows.push(row),
         _ => days.push((note.day, vec![row])),
      }
   }
   let days: Vec<String> = days
      .iter()
      .map(|(day, rows)| format!("  \"{}\": [\n{}\n  ]", date_text(*day), rows.join(",\n")))
      .collect();
   format!("{{\n{}\n}}\n", days.join(",\n"))
}

/// `YYYYMMDDTHHMMSSZ` for unix seconds.
fn ics_time(at: i64) -> String {
   let day = day_at(at.div_euclid(86_400));
   let rest = at.rem_euclid(86_400);
   format!(
      "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
      day.year,
      day.month,
      day.day,
      rest / 3600,
      rest / 60 % 60,
      rest % 60
   )
}

fn ics_escape(text: &str) -> String {
   text
      .replace('\\', "\\\\")
      .replace(';', "\\;")
      .replace(',', "\\,")
      .replace("\r\n", "\\n")
      .replace('\n', "\\n")
}

/// The notes as an iCalendar file.
#[must_use]
pub fn to_ics(notes: &[Note], now: i64, moment: impl Fn(Day, u32) -> i64) -> String {
   let mut out = String::from(
      "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//HaloCord//Calendar//EN\r\nCALSCALE:GREGORIAN\r\n",
   );
   for note in notes {
      let _ = write!(
         out,
         "BEGIN:VEVENT\r\nUID:{}@halocord\r\nDTSTAMP:{}\r\n",
         note.id,
         ics_time(now)
      );
      let _ = match note.time {
         Some(time) => write!(out, "DTSTART:{}\r\n", ics_time(moment(note.day, time))),
         None => write!(out, "DTSTART;VALUE=DATE:{}\r\n", date_text(note.day).replace('-', "")),
      };
      if note.repeat != Repeat::Never {
         let _ = write!(out, "RRULE:FREQ={}\r\n", note.repeat.name().to_uppercase());
      }
      let title = note.text.lines().next().unwrap_or_default();
      let _ = write!(out, "SUMMARY:{}\r\n", ics_escape(title));
      let _ = write!(out, "DESCRIPTION:{}\r\n", ics_escape(&note.text));
      if !note.location.is_empty() {
         let _ = write!(out, "LOCATION:{}\r\n", ics_escape(&note.location));
      }
      out.push_str("END:VEVENT\r\n");
   }
   out.push_str("END:VCALENDAR\r\n");
   out
}

/// When an event of an iCalendar feed starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
   Day(Day),
   /// On the clock of whoever reads it.
   Local(Day, u32),
   /// Unix seconds.
   Moment(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
   pub start:    Start,
   pub summary:  String,
   pub details:  String,
   pub location: String,
   pub repeat:   Repeat,
}

/// A repeat rule that says no more than how often, which is all a note can say. An event with a
/// finer rule, such as every second Tuesday until May, shows on its first day.
fn plain_rule(rule: &str) -> Repeat {
   let mut repeat = Repeat::Never;
   for part in rule.split(';') {
      match part.split_once('=') {
         Some(("FREQ", name)) => repeat = Repeat::read(&name.to_ascii_lowercase()),
         Some(("WKST", _) | ("INTERVAL", "1")) => {}
         _ => return Repeat::Never,
      }
   }
   repeat
}

fn ics_plain(text: &str) -> String {
   let mut out = String::new();
   let mut letters = text.chars();
   while let Some(letter) = letters.next() {
      if letter != '\\' {
         out.push(letter);
         continue;
      }
      match letters.next() {
         Some('n' | 'N') => out.push('\n'),
         Some(other) => out.push(other),
         None => {}
      }
   }
   out.trim().to_owned()
}

fn ics_start(value: &str) -> Option<Start> {
   let part = |from: usize, to: usize| value.get(from..to)?.parse::<u32>().ok();
   let day = parse_date(&format!("{}-{}-{}", value.get(..4)?, value.get(4..6)?, value.get(6..8)?))?;
   if value.as_bytes().get(8) != Some(&b'T') {
      return Some(Start::Day(day));
   }
   let minutes = part(9, 11)? * 60 + part(11, 13)?;
   if minutes >= 24 * 60 {
      return None;
   }
   Some(if value.ends_with('Z') {
      Start::Moment(unix(day, minutes, 0))
   } else {
      Start::Local(day, minutes)
   })
}

/// The events of an iCalendar feed, or none when `text` is not one.
#[must_use]
pub fn read_ics(text: &str) -> Option<Vec<Entry>> {
   if !text.contains("BEGIN:VCALENDAR") {
      return None;
   }
   // A long line goes on in the next one, after a space or a tab.
   let text = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
   let mut entries = Vec::new();
   let mut event: Option<(Option<Start>, Entry)> = None;
   // An alarm inside an event has a description of its own.
   let mut inside = 0_u32;
   for line in text.lines() {
      let Some((head, value)) = line.split_once(':') else {
         continue;
      };
      let name = head.split(';').next().unwrap_or_default().to_ascii_uppercase();
      match (name.as_str(), value.trim()) {
         ("BEGIN", "VEVENT") => {
            inside = 0;
            event = Some((None, Entry {
               start:    Start::Moment(0),
               summary:  String::new(),
               details:  String::new(),
               location: String::new(),
               repeat:   Repeat::Never,
            }));
         }
         ("END", "VEVENT") => {
            if let Some((Some(start), mut entry)) = event.take() {
               entry.start = start;
               if entry.summary.is_empty() {
                  "Google Calendar Event".clone_into(&mut entry.summary);
               }
               entries.push(entry);
            }
         }
         ("BEGIN", _) => inside += 1,
         ("END", _) => inside = inside.saturating_sub(1),
         (name, value) if inside == 0 => {
            if let Some((start, entry)) = &mut event {
               match name {
                  "DTSTART" => *start = ics_start(value),
                  "SUMMARY" => entry.summary = ics_plain(value),
                  "DESCRIPTION" => entry.details = ics_plain(value),
                  "LOCATION" => entry.location = ics_plain(value),
                  "RRULE" => entry.repeat = plain_rule(value),
                  _ => {}
               }
            }
         }
         _ => {}
      }
   }
   Some(entries)
}

/// The address a calendar feed is read from.
pub fn feed(url: &str) -> Result<String, &'static str> {
   let url = url.trim();
   if url.is_empty() {
      return Err("URL is empty");
   }
   let url = url.strip_prefix("webcal://").map_or_else(|| url.to_owned(), |rest| format!("https://{rest}"));
   if url.starts_with("https://") { Ok(url) } else { Err("URL must start with https:// or webcal://") }
}

pub const WEEKDAYS: [&str; 7] =
   ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[must_use]
pub fn month_name(month: u32) -> &'static str {
   MONTHS.get((month as usize).wrapping_sub(1)).copied().unwrap_or("")
}

/// `December 5, 2026`.
#[must_use]
pub fn long_date(day: Day) -> String {
   format!("{} {}, {}", month_name(day.month), day.day, day.year)
}

/// Today, Tomorrow or Yesterday, for the days that have such a name.
#[must_use]
pub fn near(day: Day, today: Day) -> Option<&'static str> {
   match days_from(day) - days_from(today) {
      0 => Some("Today"),
      1 => Some("Tomorrow"),
      -1 => Some("Yesterday"),
      _ => None,
   }
}

/// How long before a note its reminder comes, in words.
#[must_use]
pub fn before(minutes: u32) -> String {
   match minutes {
      0 => "at the time".to_owned(),
      1 => "1 minute before".to_owned(),
      60 => "1 hour before".to_owned(),
      1440 => "1 day before".to_owned(),
      hours if hours % 60 == 0 => format!("{} hours before", hours / 60),
      minutes => format!("{minutes} minutes before"),
   }
}

/// The first `most` characters of `text`.
#[must_use]
pub fn short(text: &str, most: usize) -> String {
   if text.chars().count() <= most {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
   out.push('…');
   out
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
      assert_eq!(weeks[0].1[0], day(2026, 11, 30));
      assert_eq!(weeks[0].1[1], day(2026, 12, 1));
      assert_eq!(weeks[4].1[6], day(2027, 1, 3));
      assert_eq!(weeks.len(), 5);
      assert_eq!(weeks[0].0, 49);
      let sunday = grid(2026, 12, false);
      assert_eq!(sunday[0].1[2], day(2026, 12, 1));
      assert_eq!(sunday[0].0, 49);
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

   fn note(on: Day) -> Note {
      Note {
         id:       7,
         day:      on,
         time:     Some(600),
         text:     "Call \"Sam\"".to_owned(),
         remind:   Some(10),
         reminded: None,
         category: "work".to_owned(),
         color:    0x23_A55A,
         format:   'f',
         repeat:   Repeat::Never,
         location: String::new(),
         google:   false,
      }
   }

   #[test]
   fn reminders_fire_once_in_time() {
      let once = note(day(2026, 12, 11));
      let at = unix(once.day, 600, 0);
      assert_eq!(due(&once, at - 601, 0), None);
      assert_eq!(due(&once, at - 600, 0), Some(once.day));
      assert_eq!(due(&once, at + 90_000, 0), None);
      assert_eq!(due(&Note { reminded: Some(once.day), ..once.clone() }, at, 0), None);
      assert_eq!(due(&Note { remind: None, ..once.clone() }, at, 0), None);
      let early = Note { remind: Some(1440), ..once.clone() };
      assert_eq!(due(&early, at - 86_400, 0), Some(once.day));
      let daily = Note { repeat: Repeat::Daily, reminded: Some(once.day), ..once };
      assert_eq!(due(&daily, at, 0), None);
      assert_eq!(due(&daily, at + 86_400, 0), Some(day(2026, 12, 12)));
   }

   #[test]
   fn repeats_come_back() {
      let end = Note { repeat: Repeat::Monthly, ..note(day(2027, 1, 31)) };
      assert!(end.on(day(2027, 2, 28)));
      assert!(end.on(day(2027, 3, 31)));
      assert!(!end.on(day(2027, 3, 28)));
      assert!(!end.on(day(2026, 12, 31)));
      let leap = Note { repeat: Repeat::Yearly, ..note(day(2028, 2, 29)) };
      assert!(leap.on(day(2029, 2, 28)));
      assert!(!leap.on(day(2032, 2, 28)));
      let weekly = Note { repeat: Repeat::Weekly, ..note(day(2026, 12, 11)) };
      assert!(weekly.on(day(2026, 12, 18)));
      assert!(!weekly.on(day(2026, 12, 19)));
   }

   #[test]
   fn searches() {
      let one = note(day(2026, 12, 11));
      for query in ["sam", "work", "2026-12-11", "december 11"] {
         assert!(one.found(query), "{query}");
      }
      assert!(!one.found("birthday"));
   }

   #[test]
   fn writes_and_reads_calendar_files() {
      let mut one = note(day(2026, 12, 11));
      one.text = "Lunch, then; a\\b\nBring cash".to_owned();
      one.location = "Cafe".to_owned();
      let all_day = Note { time: None, ..one.clone() };
      let file = to_ics(&[one.clone(), all_day], 0, |day, time| unix(day, time, 3600));
      assert!(file.contains("DTSTART:20261211T090000Z\r\n"));
      let entries = read_ics(&file).unwrap();
      assert_eq!(entries.len(), 2);
      assert_eq!(entries[0].start, Start::Moment(unix(one.day, 600, 3600)));
      assert_eq!(entries[0].summary, "Lunch, then; a\\b");
      assert_eq!(entries[0].details, one.text);
      assert_eq!(entries[0].location, "Cafe");
      assert_eq!(entries[1].start, Start::Day(one.day));
   }

   #[test]
   fn reads_google_feeds() {
      let feed = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Europe/Paris:20261224T183000\r\n\
                  SUMMARY:Dinner wi\r\n th Sam\r\nBEGIN:VALARM\r\nDESCRIPTION:Alarm\r\nEND:VALARM\r\n\
                  END:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261225\r\nEND:VEVENT\r\n\
                  BEGIN:VEVENT\r\nSUMMARY:No start\r\nEND:VEVENT\r\nEND:VCALENDAR";
      let entries = read_ics(feed).unwrap();
      assert_eq!(entries.len(), 2);
      assert_eq!(entries[0].summary, "Dinner with Sam");
      assert_eq!(entries[0].details, "");
      assert_eq!(entries[0].start, Start::Local(day(2026, 12, 24), 1110));
      assert_eq!(entries[1].summary, "Google Calendar Event");
      assert_eq!(read_ics("<html>"), None);
      assert_eq!(plain_rule("FREQ=YEARLY;WKST=MO"), Repeat::Yearly);
      assert_eq!(plain_rule("FREQ=WEEKLY;UNTIL=20260101"), Repeat::Never);
      assert_eq!(super::feed("webcal://a/b"), Ok("https://a/b".to_owned()));
      assert!(super::feed("http://a").is_err());
   }

   #[test]
   fn names_days() {
      assert_eq!(long_date(day(2026, 12, 5)), "December 5, 2026");
      assert_eq!(near(day(2027, 1, 1), day(2026, 12, 31)), Some("Tomorrow"));
      assert_eq!(near(day(2026, 12, 29), day(2026, 12, 31)), None);
      assert_eq!(before(120), "2 hours before");
      assert_eq!(read_color("#23a55a"), Some(0x23_A55A));
      assert_eq!(short("abcdef", 4), "abc…");
   }

   #[test]
   fn saves_and_reads_dates() {
      assert_eq!(parse_date("2026-02-29"), None);
      assert_eq!(parse_date("2028-02-29"), Some(day(2028, 2, 29)));
      let one = Note { time: None, ..note(day(2026, 1, 2)) };
      assert_eq!(
         save(&[one.clone()]),
         "[{\"id\":\"7\",\"date\":\"2026-01-02\",\"time\":null,\"text\":\"Call \\\"Sam\\\"\",\"remind\":10,\
          \"reminded\":false,\"remindedOn\":null,\"category\":\"work\",\"color\":\"#23a55a\",\"format\":\"f\",\
          \"repeat\":\"none\",\"location\":\"\"}]"
      );
      let file = export(&[one], |day, time| unix(day, time, 0));
      assert!(file.starts_with("{\n  \"2026-01-02\": [\n"));
      assert!(file.contains("\"timestamp\": 1767344400000"));
      assert!(file.contains("\"allDay\": true"));
   }
}
