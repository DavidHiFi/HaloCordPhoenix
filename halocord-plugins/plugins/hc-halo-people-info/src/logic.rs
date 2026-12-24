//! Dates, member flags and search results for Last active and Mod View, with no Sunbird calls, so
//! it tests on the host.

/// Discord's epoch, 2015-01-01, in milliseconds since the Unix epoch.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;
const DAY: u64 = 86_400_000;

/// When a Discord id was made, in milliseconds since the Unix epoch.
#[must_use]
pub const fn created_at(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// Milliseconds since the Unix epoch of a Discord timestamp like `2026-12-09T07:14:21.513+00:00`.
#[must_use]
pub fn iso_ms(text: &str) -> Option<u64> {
   let bytes = text.as_bytes();
   let number = |from: usize, len: usize| -> Option<i64> { text.get(from..from + len)?.parse().ok() };
   if bytes.len() < 19 || bytes.get(4) != Some(&b'-') || bytes.get(10) != Some(&b'T') {
      return None;
   }
   let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
   let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
   let mut rest = &text[19..];
   let mut millis = 0_i64;
   if let Some(fraction) = rest.strip_prefix('.') {
      let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
      rest = &fraction[digits.len()..];
      millis = format!("{digits:0<3}").get(..3)?.parse().ok()?;
   }
   let offset = match rest.as_bytes().first() {
      Some(sign @ (b'+' | b'-')) => {
         let hours: i64 = rest.get(1..3)?.parse().ok()?;
         let minutes: i64 = rest.get(4..6)?.parse().ok()?;
         let total = hours * 60 + minutes;
         if *sign == b'+' { total } else { -total }
      },
      _ => 0,
   };
   let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second - offset * 60;
   u64::try_from(seconds * 1_000 + millis).ok()
}

/// Days from 1970-01-01, by Howard Hinnant's days_from_civil.
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let year_of_era = year - era * 400;
   let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
   era * 146_097 + day_of_era - 719_468
}

/// Year, month and day of a count of days from 1970-01-01, by Howard Hinnant's civil_from_days.
const fn civil_from_days(days: i64) -> (i64, i64, i64) {
   let days = days + 719_468;
   let era = days.div_euclid(146_097);
   let day_of_era = days - era * 146_097;
   let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_index = (5 * day_of_year + 2) / 153;
   let day = day_of_year - (153 * month_index + 2) / 5 + 1;
   let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
   let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
   (year, month, day)
}

/// `at` as a local date and time, `offset` seconds east of UTC, like `2024-05-03 14:22`.
#[must_use]
pub fn local_time(at: u64, offset: i32) -> String {
   let seconds = i64::try_from(at / 1_000).unwrap_or(0) + i64::from(offset);
   let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
   let in_day = seconds.rem_euclid(86_400);
   format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", in_day / 3_600, in_day % 3_600 / 60)
}

/// How long ago `at` was, in plain words: "just now", "5 minutes ago", "3 hours ago",
/// "2 days ago", "4 months ago", "3 years ago". A time ahead says "in ...".
#[must_use]
pub fn ago(at: u64, now: u64) -> String {
   let (gap, ahead) = if at > now { (at - now, true) } else { (now - at, false) };
   let unit = |count: u64, one: &str| {
      let words = format!("{count} {one}{}", if count == 1 { "" } else { "s" });
      if ahead { format!("in {words}") } else { format!("{words} ago") }
   };
   match gap {
      gap if gap < 60_000 => "just now".to_owned(),
      gap if gap < 3_600_000 => unit(gap / 60_000, "minute"),
      gap if gap < DAY => unit(gap / 3_600_000, "hour"),
      gap if gap < 61 * DAY => unit(gap / DAY, "day"),
      gap if gap < 730 * DAY => unit(gap / (30 * DAY), "month"),
      gap => unit(gap / (365 * DAY), "year"),
   }
}

/// `at` as "2024-05-03 14:22 (2 days ago)".
#[must_use]
pub fn when(at: u64, now: u64, offset: i32) -> String {
   format!("{} ({})", local_time(at, offset), ago(at, now))
}

/// The plain names of a member's flags.
#[must_use]
pub fn member_flags(flags: u64) -> Vec<&'static str> {
   const NAMES: [(u64, &str); 9] = [
      (1 << 0, "Left and came back"),
      (1 << 1, "Finished onboarding"),
      (1 << 2, "Skips verification"),
      (1 << 3, "Started onboarding"),
      (1 << 4, "Guest (voice only)"),
      (1 << 5, "Started the Server Guide"),
      (1 << 6, "Finished the Server Guide"),
      (1 << 7, "Name held by AutoMod"),
      (1 << 10, "Server tag held by AutoMod"),
   ];
   NAMES.iter().filter(|(bit, _)| flags & bit != 0).map(|(_, name)| *name).collect()
}

/// The search path for someone's messages: in a server, or in a DM or group chat.
#[must_use]
pub fn search_path(guild: Option<u64>, channel: Option<u64>, user: u64) -> Option<String> {
   match (guild, channel) {
      (Some(guild), _) => Some(format!("/guilds/{guild}/messages/search?author_id={user}")),
      (None, Some(channel)) => Some(format!("/channels/{channel}/messages/search?author_id={user}")),
      (None, None) => None,
   }
}

/// A message's link.
#[must_use]
pub fn message_link(guild: Option<u64>, channel: u64, message: u64) -> String {
   match guild {
      Some(guild) => format!("https://discord.com/channels/{guild}/{channel}/{message}"),
      None => format!("https://discord.com/channels/@me/{channel}/{message}"),
   }
}

/// A message's text cut to `most` characters, on one line, for a preview.
#[must_use]
pub fn preview(text: &str, most: usize) -> String {
   let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
   if line.chars().count() <= most {
      return line;
   }
   let cut: String = line.chars().take(most).collect();
   format!("{}…", cut.trim_end())
}

/// A count with thousands separated, like 12,345.
#[must_use]
pub fn count(number: u64) -> String {
   let digits = number.to_string();
   let mut out = String::new();
   for (index, digit) in digits.chars().enumerate() {
      if index > 0 && (digits.len() - index) % 3 == 0 {
         out.push(',');
      }
      out.push(digit);
   }
   out
}

/// The `LIKE` pattern for `channel`'s cache row, whichever server holds it (`<guild:020>:<channel:020>`).
#[must_use]
pub fn channel_pattern(channel: u64) -> String {
   format!("%:{channel:020}")
}

/// The server in a channel row's cache key, `None` for a DM's (server 0). Sunbird's desktop place
/// never names the server, so it is read from here.
#[must_use]
pub fn guild_in_key(key: &str) -> Option<u64> {
   key.split_once(':')?.0.parse().ok().filter(|guild| *guild != 0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_server_comes_from_the_channel_key() {
      assert_eq!(channel_pattern(42), "%:00000000000000000042");
      assert_eq!(guild_in_key("00112233445566778899:00000000000000000042"), Some(112_233_445_566_778_899));
      assert_eq!(guild_in_key("00000000000000000000:00000000000000000042"), None);
      assert_eq!(guild_in_key("junk"), None);
   }

   #[test]
   fn ids_to_times() {
      assert_eq!(created_at(175_928_847_299_117_063), 1_462_015_105_796);
   }

   #[test]
   fn iso_and_local_time_round_trip() {
      let at = iso_ms("2024-05-03T14:22:00+00:00").unwrap_or_default();
      assert_eq!(local_time(at, 0), "2024-05-03 14:22");
      assert_eq!(local_time(at, -8 * 3_600), "2024-05-03 06:22");
      assert_eq!(local_time(at, 10 * 3_600), "2024-05-04 00:22");
      assert_eq!(local_time(iso_ms("2000-02-29T00:00:00Z").unwrap_or_default(), 0), "2000-02-29 00:00");
      assert_eq!(iso_ms("garbage"), None);
   }

   #[test]
   fn ago_words() {
      let now = 10 * 365 * DAY;
      assert_eq!(ago(now - 10_000, now), "just now");
      assert_eq!(ago(now - 60_000, now), "1 minute ago");
      assert_eq!(ago(now - 3 * 3_600_000, now), "3 hours ago");
      assert_eq!(ago(now - 2 * DAY, now), "2 days ago");
      assert_eq!(ago(now - 90 * DAY, now), "3 months ago");
      assert_eq!(ago(now - 800 * DAY, now), "2 years ago");
      assert_eq!(ago(now + 2 * 3_600_000, now), "in 2 hours");
   }

   #[test]
   fn flags_by_name() {
      assert_eq!(member_flags(0b101), vec!["Left and came back", "Skips verification"]);
      assert!(member_flags(0).is_empty());
   }

   #[test]
   fn search_paths_and_links() {
      assert_eq!(search_path(Some(1), Some(2), 3).as_deref(), Some("/guilds/1/messages/search?author_id=3"));
      assert_eq!(search_path(None, Some(2), 3).as_deref(), Some("/channels/2/messages/search?author_id=3"));
      assert_eq!(search_path(None, None, 3), None);
      assert_eq!(message_link(None, 2, 3), "https://discord.com/channels/@me/2/3");
      assert_eq!(message_link(Some(1), 2, 3), "https://discord.com/channels/1/2/3");
   }

   #[test]
   fn previews_and_counts() {
      assert_eq!(preview("hello\n  there", 50), "hello there");
      assert_eq!(preview("abcdefgh", 4), "abcd…");
      assert_eq!(count(12_345), "12,345");
      assert_eq!(count(999), "999");
      assert_eq!(count(1_000_000), "1,000,000");
   }
}
