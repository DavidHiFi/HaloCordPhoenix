//! The parts of Modes that need no host: time windows, trigger choice and the JSON the plugin
//! writes, all in TestCord's own shape so its shared mode files import here and back.

pub const STATUSES: [(&str, &str); 4] = [("online", "Online"), ("idle", "Idle"), ("dnd", "Do Not Disturb"), ("invisible", "Invisible")];
pub const FILE_ENDINGS: [&str; 2] = [".tcmode", ".kcmode"];
pub const ENVELOPE_KIND: &str = "testcord-mode";

/// What a mode does to the custom status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Custom {
   Leave,
   Clear,
   Set { text: String, emoji: Option<String> },
}

/// When a mode switches on by itself. Game triggers from shared files are kept but never match,
/// since Sunbird can't see running games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auto {
   Time { start: String, end: String },
   Guild(Vec<u64>),
   Game(Vec<String>),
}

impl Auto {
   /// Lower wins, as in TestCord: a game beats a server beats a time.
   #[must_use]
   pub const fn priority(&self) -> u8 {
      match self {
         Self::Game(_) => 0,
         Self::Guild(_) => 1,
         Self::Time { .. } => 2,
      }
   }

   #[must_use]
   pub fn matches(&self, minutes: u32, guild: Option<u64>) -> bool {
      match self {
         Self::Time { start, end } => match (hhmm(start), hhmm(end)) {
            (Some(start), Some(end)) => in_window(minutes, start, end),
            _ => false,
         },
         Self::Guild(ids) => guild.is_some_and(|guild| ids.contains(&guild)),
         Self::Game(_) => false,
      }
   }
}

#[must_use]
pub fn quoted(text: &str) -> String {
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

/// A JSON object from keys and values that are already JSON.
#[must_use]
pub fn object(fields: &[(&str, String)]) -> String {
   let parts: Vec<String> = fields.iter().map(|(key, value)| format!("{}:{value}", quoted(key))).collect();
   format!("{{{}}}", parts.join(","))
}

#[must_use]
pub fn clip(text: &str, max: usize) -> String {
   text.trim().chars().take(max).collect()
}

/// `HH:MM` as minutes after midnight.
#[must_use]
pub fn hhmm(text: &str) -> Option<u32> {
   let (hours, minutes) = text.trim().split_once(':')?;
   let hours: u32 = hours.trim().parse().ok()?;
   let minutes: u32 = minutes.trim().get(..2).unwrap_or(minutes.trim()).parse().ok()?;
   (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

#[must_use]
pub fn clock(minutes: u32) -> String {
   format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// Reads `22:00-07:00` or `22:00 to 07:00` into a tidy start and end.
#[must_use]
pub fn window(text: &str) -> Option<(String, String)> {
   let text = text.trim();
   let (start, end) = text.split_once(" to ").or_else(|| text.split_once('-'))?;
   Some((clock(hhmm(start)?), clock(hhmm(end)?)))
}

/// Whether `now` falls in `[start, end)`, wrapping past midnight. Equal ends never match.
#[must_use]
pub const fn in_window(now: u32, start: u32, end: u32) -> bool {
   if start == end {
      return false;
   }
   if start < end { now >= start && now < end } else { now >= start || now < end }
}

/// Minutes after local midnight for a Unix time in milliseconds and a UTC offset in minutes.
#[must_use]
#[expect(clippy::cast_possible_truncation, reason = "rem_euclid keeps it in 0..1440")]
pub fn local_minutes(ms: u64, offset: i64) -> u32 {
   let minutes = i64::try_from(ms / 60_000).unwrap_or(0) + offset;
   minutes.rem_euclid(1440) as u32
}

#[must_use]
pub fn zone(offset: i64) -> String {
   let sign = if offset < 0 { '-' } else { '+' };
   let abs = offset.unsigned_abs();
   if abs % 60 == 0 { format!("UTC{sign}{}", abs / 60) } else { format!("UTC{sign}{}:{:02}", abs / 60, abs % 60) }
}

/// The index of the mode to switch to: the matching trigger with the best priority, the first on a tie.
#[must_use]
pub fn best(autos: &[Option<Auto>], minutes: u32, guild: Option<u64>) -> Option<usize> {
   autos
      .iter()
      .enumerate()
      .filter_map(|(at, auto)| auto.as_ref().filter(|auto| auto.matches(minutes, guild)).map(|auto| (auto.priority(), at)))
      .min()
      .map(|(_, at)| at)
}

/// The body for `PATCH /users/@me/settings`, or none when the mode leaves both alone.
#[must_use]
pub fn settings_body(status: Option<&str>, custom: &Custom) -> Option<String> {
   let mut fields = Vec::new();
   if let Some(status) = status.filter(|s| STATUSES.iter().any(|(key, _)| key == s)) {
      fields.push(("status", quoted(status)));
   }
   match custom {
      Custom::Leave => {},
      Custom::Clear => fields.push(("custom_status", "null".to_owned())),
      Custom::Set { text, emoji } => {
         let mut inner = vec![("text", quoted(text)), ("expires_at", "null".to_owned())];
         if let Some(emoji) = emoji.as_deref().filter(|e| !e.is_empty()) {
            inner.push(("emoji_name", quoted(emoji)));
         }
         fields.push(("custom_status", object(&inner)));
      },
   }
   (!fields.is_empty()).then(|| object(&fields))
}

#[must_use]
pub fn status_label(key: &str) -> &str {
   STATUSES.iter().find(|(k, _)| *k == key).map_or(key, |(_, label)| label)
}

/// Server IDs typed as a list, keeping the first 20 that look like IDs.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   let mut out: Vec<u64> = Vec::new();
   for part in text.split(|c: char| !c.is_ascii_digit()) {
      if (17..=20).contains(&part.len())
         && let Ok(id) = part.parse()
         && !out.contains(&id)
      {
         out.push(id);
      }
   }
   out.truncate(20);
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn windows_wrap_midnight() {
      assert!(in_window(23 * 60, 22 * 60, 7 * 60));
      assert!(in_window(60, 22 * 60, 7 * 60));
      assert!(!in_window(12 * 60, 22 * 60, 7 * 60));
      assert!(in_window(9 * 60, 9 * 60, 17 * 60));
      assert!(!in_window(17 * 60, 9 * 60, 17 * 60));
      assert!(!in_window(5, 5, 5));
      assert_eq!(window("22:00-7:00"), Some(("22:00".to_owned(), "07:00".to_owned())));
      assert_eq!(window("9:30 to 17:05"), Some(("09:30".to_owned(), "17:05".to_owned())));
      assert_eq!(window("25:00-07:00"), None);
      assert_eq!(hhmm("07:45:00"), Some(465));
   }

   #[test]
   fn local_time_and_zone() {
      // 2026-12-11 10:30 UTC.
      let ms = 1_796_985_000_000;
      assert_eq!(clock(local_minutes(ms, 0)), "10:30");
      assert_eq!(clock(local_minutes(ms, 660)), "21:30");
      assert_eq!(clock(local_minutes(ms, -720)), "22:30");
      assert_eq!(zone(660), "UTC+11");
      assert_eq!(zone(-210), "UTC-3:30");
   }

   #[test]
   fn best_trigger_wins() {
      let night = Some(Auto::Time { start: "22:00".to_owned(), end: "07:00".to_owned() });
      let server = Some(Auto::Guild(vec![5]));
      let game = Some(Auto::Game(vec!["Osu!".to_owned()]));
      let autos = [night.clone(), None, server, game];
      assert_eq!(best(&autos, 23 * 60, Some(5)), Some(2));
      assert_eq!(best(&autos, 23 * 60, Some(6)), Some(0));
      assert_eq!(best(&autos, 12 * 60, None), None);
      assert_eq!(best(&[night], 23 * 60, None), Some(0));
   }

   #[test]
   fn settings_bodies() {
      assert_eq!(settings_body(None, &Custom::Leave), None);
      assert_eq!(settings_body(Some("dnd"), &Custom::Leave).as_deref(), Some("{\"status\":\"dnd\"}"));
      assert_eq!(settings_body(Some("asleep"), &Custom::Clear).as_deref(), Some("{\"custom_status\":null}"));
      assert_eq!(
         settings_body(Some("idle"), &Custom::Set { text: "say \"hi\"".to_owned(), emoji: Some("🌙".to_owned()) }).as_deref(),
         Some("{\"status\":\"idle\",\"custom_status\":{\"text\":\"say \\\"hi\\\"\",\"expires_at\":null,\"emoji_name\":\"🌙\"}}")
      );
      // Too long for an ID, and repeats, are left out.
      assert_eq!(ids("123, 12345678901234567, x 98765432109876543210 12345678901234567"), vec![12_345_678_901_234_567]);
   }
}
