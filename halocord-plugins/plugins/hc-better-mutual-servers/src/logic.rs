//! The pure parts of Better Mutual Servers: reading join times, writing dates and picking roles.

/// A server role, as the client keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
   pub id:       u64,
   pub name:     String,
   /// The role colour as 0xRRGGBB, or none for the default colour.
   pub color:    Option<u32>,
   pub position: i64,
}

/// How a join date is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
   /// "Mar 12, 2024", as the original wrote it.
   Medium,
   /// "12 March 2024".
   Long,
   /// "2024-03-12".
   Numeric,
   /// "2 years ago".
   Relative,
}

const MONTHS: [&str; 12] =
   ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Seconds since the Unix epoch for an ISO 8601 time like `2024-03-12T10:00:00.000+00:00`, or
/// none when it is not one.
#[must_use]
pub fn unix(text: &str) -> Option<i64> {
   let bytes = text.as_bytes();
   if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[13] != b':' {
      return None;
   }
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   // Days from civil, after Howard Hinnant.
   let y = if month <= 2 { year - 1 } else { year };
   let era = y.div_euclid(400);
   let yoe = y - era * 400;
   let mp = (month + 9) % 12;
   let doy = (153 * mp + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + doe - 719_468;
   let mut total = days * 86_400 + hour * 3600 + minute * 60 + second;
   let rest = &text[19..];
   let zone = rest.trim_start_matches(|ch: char| ch == '.' || ch.is_ascii_digit());
   if let Some(sign) = zone.chars().next().filter(|ch| *ch == '+' || *ch == '-') {
      let hours = zone.get(1..3)?.parse::<i64>().ok()?;
      let minutes = zone.get(4..6).and_then(|text| text.parse::<i64>().ok()).unwrap_or(0);
      let offset = hours * 3600 + minutes * 60;
      total += if sign == '+' { -offset } else { offset };
   }
   Some(total)
}

/// The year, month (1 to 12) and day of `seconds` since the epoch.
#[must_use]
pub fn civil(seconds: i64) -> (i64, usize, i64) {
   let days = seconds.div_euclid(86_400) + 719_468;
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

/// How long ago `then` was from `now`, both in seconds, in plain words.
#[must_use]
pub fn ago(then: i64, now: i64) -> String {
   let gap = (now - then).max(0);
   let (count, unit) = match gap {
      0..86_400 => return "today".to_owned(),
      86_400..2_592_000 => (gap / 86_400, "day"),
      2_592_000..31_536_000 => (gap / 2_592_000, "month"),
      _ => (gap / 31_536_000, "year"),
   };
   if count == 1 { format!("a {unit} ago") } else { format!("{count} {unit}s ago") }
}

/// `then` in seconds since the epoch written in `style`, shifted by `offset` seconds for the
/// local zone, with `now` for the relative style.
#[must_use]
pub fn date(then: i64, offset: i64, now: i64, style: DateStyle) -> String {
   let (year, month, day) = civil(then + offset);
   let name = MONTHS[month - 1];
   match style {
      DateStyle::Medium => format!("{} {day}, {year}", &name[..3]),
      DateStyle::Long => format!("{day} {name} {year}"),
      DateStyle::Numeric => format!("{year}-{month:02}-{day:02}"),
      DateStyle::Relative => ago(then, now),
   }
}

/// The roles in `held` that `roles` names, highest first as Discord sorts them.
#[must_use]
pub fn held<'a>(held: &[u64], roles: &'a [Role]) -> Vec<&'a Role> {
   let mut list: Vec<&Role> = roles.iter().filter(|role| held.contains(&role.id)).collect();
   list.sort_by(|a, b| b.position.cmp(&a.position).then(a.id.cmp(&b.id)));
   list
}

/// Names joined like "A, B and C".
#[must_use]
pub fn join(names: &[&str]) -> String {
   match names {
      [] => String::new(),
      [one] => (*one).to_owned(),
      [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
   }
}

/// The line under a server: the join date, up to `most` role names and "+N" for the rest.
#[must_use]
#[cfg_attr(not(test), allow(dead_code))]
pub fn summary(joined: Option<&str>, roles: &[&Role], most: usize) -> String {
   let mut parts = Vec::new();
   if let Some(joined) = joined {
      parts.push(format!("Joined {joined}"));
   }
   parts.extend(roles.iter().take(most).map(|role| role.name.clone()));
   if roles.len() > most {
      parts.push(format!("+{}", roles.len() - most));
   }
   parts.join("  ·  ")
}

/// The roles past the first `most`, named for the "+N" hint.
#[must_use]
pub fn hidden(roles: &[&Role], most: usize) -> String {
   let names: Vec<&str> = roles.iter().skip(most).map(|role| role.name.as_str()).collect();
   join(&names)
}

/// A small map that forgets everything once it holds `most` entries.
pub struct Capped<K, V> {
   most: usize,
   map:  std::collections::HashMap<K, V>,
}

impl<K: std::hash::Hash + Eq, V> Capped<K, V> {
   #[must_use]
   pub fn new(most: usize) -> Self {
      Self { most, map: std::collections::HashMap::new() }
   }

   #[must_use]
   pub fn get(&self, key: &K) -> Option<&V> {
      self.map.get(key)
   }

   pub fn put(&mut self, key: K, value: V) {
      if self.map.len() >= self.most && !self.map.contains_key(&key) {
         self.map.clear();
      }
      self.map.insert(key, value);
   }

   #[must_use]
   #[cfg_attr(not(test), allow(dead_code))]
   pub fn len(&self) -> usize {
      self.map.len()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn role(id: u64, name: &str, position: i64) -> Role {
      Role { id, name: name.to_owned(), color: None, position }
   }

   #[test]
   fn reads_and_writes_dates() {
      let then = unix("2024-03-12T10:00:00.000000+00:00").unwrap();
      assert_eq!(then, 1_710_237_600);
      assert_eq!(civil(then), (2024, 3, 12));
      assert_eq!(date(then, 0, then, DateStyle::Medium), "Mar 12, 2024");
      assert_eq!(date(then, 0, then, DateStyle::Long), "12 March 2024");
      assert_eq!(date(then, 0, then, DateStyle::Numeric), "2024-03-12");
      // Late in the evening UTC is the next day in Sydney.
      let late = unix("2024-03-12T20:00:00Z").unwrap();
      assert_eq!(date(late, 11 * 3600, late, DateStyle::Numeric), "2024-03-13");
      assert_eq!(unix("not a time"), None);
   }

   #[test]
   fn says_how_long_ago() {
      let now = 1_800_000_000;
      assert_eq!(ago(now - 60, now), "today");
      assert_eq!(ago(now - 86_400, now), "a day ago");
      assert_eq!(ago(now - 5 * 86_400, now), "5 days ago");
      assert_eq!(ago(now - 3 * 2_592_000, now), "3 months ago");
      assert_eq!(ago(now - 2 * 31_536_000, now), "2 years ago");
      assert_eq!(ago(now + 10, now), "today");
   }

   #[test]
   fn picks_roles_highest_first() {
      let roles = [role(1, "Member", 1), role(2, "Mod", 5), role(3, "Admin", 9), role(4, "Other", 3)];
      let mine = held(&[1, 2, 3], &roles);
      let names: Vec<&str> = mine.iter().map(|role| role.name.as_str()).collect();
      assert_eq!(names, ["Admin", "Mod", "Member"]);
      assert_eq!(summary(Some("Mar 12, 2024"), &mine, 2), "Joined Mar 12, 2024  ·  Admin  ·  Mod  ·  +1");
      assert_eq!(hidden(&mine, 2), "Member");
      assert_eq!(summary(None, &mine, 5), "Admin  ·  Mod  ·  Member");
      assert_eq!(summary(None, &[], 2), "");
   }

   #[test]
   fn joins_names() {
      assert_eq!(join(&[]), "");
      assert_eq!(join(&["A"]), "A");
      assert_eq!(join(&["A", "B"]), "A and B");
      assert_eq!(join(&["A", "B", "C"]), "A, B and C");
   }

   #[test]
   fn cache_is_capped() {
      let mut cache = Capped::new(2);
      cache.put(1, "a");
      cache.put(2, "b");
      cache.put(2, "c");
      assert_eq!(cache.len(), 2);
      cache.put(3, "d");
      assert_eq!(cache.len(), 1);
      assert_eq!(cache.get(&3), Some(&"d"));
   }
}
