//! Fake DMs' logic: when a fake message says it was sent, its id and JSON, and where the
//! fake messages of a channel fall in a page of history Discord hands back.

/// Discord's epoch, 2015-01-01, in milliseconds since the Unix epoch.
pub const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// The low bits fake ids carry, so they never match an id Discord gave out in the same
/// millisecond (Discord's worker and process bits are never all ones).
const FAKE_BITS: u64 = 0x3E_0000;

/// The id of a fake message said to be sent at `ms`, the `sequence`th made.
#[must_use]
pub fn fake_id(ms: u64, sequence: u64) -> u64 {
   (ms.saturating_sub(DISCORD_EPOCH) << 22) | FAKE_BITS | (sequence & 0xFFFF)
}

/// When the message with Discord id `id` was sent, in Unix milliseconds.
#[must_use]
pub fn id_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", letter as u32)),
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// Days since 1970-01-01 to a civil (year, month, day), after Howard Hinnant's algorithm.
fn civil(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "1..=31 and 1..=12")]
   (year, month as u32, day as u32)
}

/// Days since 1970-01-01 of a civil date.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year.rem_euclid(400);
   let month = i64::from(month);
   let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// Unix milliseconds as Discord writes a timestamp, in UTC.
#[must_use]
pub fn iso(ms: u64) -> String {
   let secs = ms / 1000;
   #[expect(clippy::cast_possible_wrap, reason = "milliseconds since 1970 fit an i64 for ages")]
   let (year, month, day) = civil((secs / 86_400) as i64);
   let rest = secs % 86_400;
   format!(
      "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}+00:00",
      rest / 3600,
      rest % 3600 / 60,
      rest % 60,
      ms % 1000
   )
}

fn unit_ms(unit: &str) -> Option<u64> {
   Some(match unit {
      "s" | "sec" | "secs" | "second" | "seconds" => 1000,
      "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
      "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
      "d" | "day" | "days" => 86_400_000,
      "w" | "week" | "weeks" => 604_800_000,
      _ => return None,
   })
}

/// `5m ago`, `-30s`, `+10m`, `2 hours ago`, `1d`: a time relative to `now`.
fn relative(text: &str, now: u64) -> Option<u64> {
   let (back, text) = if let Some(rest) = text.strip_suffix("ago") {
      (true, rest.trim())
   } else if let Some(rest) = text.strip_prefix('-') {
      (true, rest.trim())
   } else if let Some(rest) = text.strip_prefix('+') {
      (false, rest.trim())
   } else {
      (false, text)
   };
   let split = text.find(|letter: char| !letter.is_ascii_digit())?;
   let (count, unit) = text.split_at(split);
   let count: u64 = count.parse().ok()?;
   let span = count.checked_mul(unit_ms(unit.trim())?)?;
   if back { now.checked_sub(span) } else { now.checked_add(span) }
}

fn clock(text: &str) -> Option<u64> {
   let mut parts = text.split(':');
   let hour: u64 = parts.next()?.parse().ok()?;
   let minute: u64 = parts.next()?.parse().ok()?;
   let second: u64 = parts.next().map_or(Some(0), |part| part.parse().ok())?;
   if parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
      return None;
   }
   Some(((hour * 60 + minute) * 60 + second) * 1000)
}

fn date(text: &str) -> Option<i64> {
   let mut parts = text.split('-');
   let year: i64 = parts.next()?.parse().ok()?;
   let month: u32 = parts.next()?.parse().ok()?;
   let day: u32 = parts.next()?.parse().ok()?;
   if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   Some(days_from_civil(year, month, day))
}

/// When a fake message says it was sent, in Unix milliseconds, from what was typed: `now`,
/// `5m ago`, `-30s`, `+10m`, `14:30` (today), `2026-11-20` or `2026-11-20 14:30`. `now` is in
/// Unix milliseconds and `offset` is the local time's seconds east of UTC. Empty is `now`.
#[must_use]
pub fn parse_when(input: &str, now: u64, offset: i32) -> Option<u64> {
   let text = input.trim().to_ascii_lowercase();
   if text.is_empty() || text == "now" {
      return Some(now);
   }
   if let Some(at) = relative(&text, now) {
      return Some(at);
   }
   let offset_ms = i64::from(offset) * 1000;
   let to_utc = |local: i64| u64::try_from(local - offset_ms).ok();
   if let Some(time) = clock(&text) {
      #[expect(clippy::cast_possible_wrap, reason = "milliseconds since 1970 fit an i64")]
      let local_now = now as i64 + offset_ms;
      let today = local_now.div_euclid(86_400_000) * 86_400_000;
      #[expect(clippy::cast_possible_wrap, reason = "under a day")]
      return to_utc(today + time as i64);
   }
   let (day, time) = match text.split_once([' ', 't']) {
      Some((day, time)) => (day, clock(time.trim())?),
      None => (text.as_str(), 0),
   };
   #[expect(clippy::cast_possible_wrap, reason = "under a day")]
   to_utc(date(day)? * 86_400_000 + time as i64)
}

/// The JSON of a fake message as a MESSAGE_CREATE carries it.
#[must_use]
pub fn message_json(id: u64, channel: u64, guild: Option<u64>, author: &str, content: &str) -> String {
   let guild = guild.map_or_else(String::new, |guild| format!("\"guild_id\":\"{guild}\","));
   format!(
      "{{\"id\":\"{id}\",\"channel_id\":\"{channel}\",{guild}\"author\":{author},\"content\":{},\
       \"type\":0,\"flags\":0,\"tts\":false,\"mention_everyone\":false,\"mentions\":[],\
       \"mention_roles\":[],\"attachments\":[],\"embeds\":[],\"components\":[],\"pinned\":false,\
       \"timestamp\":\"{}\",\"edited_timestamp\":null}}",
      quoted(content),
      iso(id_ms(id))
   )
}

/// A stand-in author for someone Discord wouldn't describe.
#[must_use]
pub fn unknown_author(id: u64) -> String {
   format!(
      "{{\"id\":\"{id}\",\"username\":\"unknown\",\"global_name\":null,\"discriminator\":\"0\",\
       \"avatar\":null,\"public_flags\":0}}"
   )
}

/// Which ids of a channel's history a page holds: fake messages with ids in it are added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
   /// Fakes above this id (exclusive) go in, when set.
   pub above: Option<u64>,
   /// Fakes below this id (exclusive) go in, when set.
   pub below: Option<u64>,
}

impl Window {
   #[must_use]
   pub fn holds(self, id: u64) -> bool {
      self.above.is_none_or(|above| id > above) && self.below.is_none_or(|below| id < below)
   }
}

/// The ids a page of `GET /channels/{id}/messages` covers, from its query and the ids Discord
/// answered with. A page shorter than its limit reached the end it was read towards, so the
/// fakes past that end go in too.
#[must_use]
pub fn window(query: &[(String, String)], ids: &[u64]) -> Window {
   let find = |key: &str| {
      query.iter().find(|(name, _)| name == key).and_then(|(_, value)| value.parse::<u64>().ok())
   };
   let limit = query
      .iter()
      .find(|(name, _)| name == "limit")
      .and_then(|(_, value)| value.parse::<usize>().ok())
      .unwrap_or(50);
   let full = ids.len() >= limit;
   let lowest = ids.iter().min().copied();
   let highest = ids.iter().max().copied();
   // Strictly inside the lowest and highest real ids, or past them where the page is the end.
   let low = |reached_start: bool| if reached_start { None } else { lowest.map(|id| id - 1) };
   let high = |reached_end: bool| if reached_end { None } else { highest.map(|id| id + 1) };
   if let Some(before) = find("before") {
      Window {
         above: low(!full),
         below: Some(before),
      }
   } else if let Some(after) = find("after") {
      Window {
         above: Some(after),
         below: high(!full),
      }
   } else if find("around").is_some() {
      if ids.is_empty() {
         // Nothing around the asked-for message: no fakes either.
         return Window {
            above: Some(u64::MAX),
            below: Some(0),
         };
      }
      Window {
         above: low(false),
         below: high(false),
      }
   } else {
      // The newest page: everything newer than its oldest, and all of it when it is all there is.
      Window {
         above: low(!full),
         below: None,
      }
   }
}

/// `real` (Discord's page, newest first, each as its id and JSON) with `fakes` merged in by id,
/// as one JSON array.
#[must_use]
pub fn merge(real: Vec<(u64, String)>, fakes: Vec<(u64, String)>) -> String {
   let mut all = real;
   all.extend(fakes);
   all.sort_by_key(|item| std::cmp::Reverse(item.0));
   all.dedup_by_key(|(id, _)| *id);
   let joined: Vec<String> = all.into_iter().map(|(_, json)| json).collect();
   format!("[{}]", joined.join(","))
}

/// The message a request path names: `/channels/{c}/messages/{m}...`,
/// `/channels/{c}/messages/pins/{m}` or `/channels/{c}/pins/{m}`.
#[must_use]
pub fn path_message(path: &str) -> Option<u64> {
   let path = path.split('?').next().unwrap_or(path);
   let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
   if parts.first() != Some(&"channels") {
      return None;
   }
   let number = |at: usize| parts.get(at).and_then(|part| part.parse::<u64>().ok());
   match (parts.get(2).copied(), parts.get(3).copied()) {
      (Some("messages"), Some("pins")) => number(4),
      (Some("messages"), _) => number(3),
      (Some("pins"), _) => number(3),
      _ => None,
   }
}

/// Whether `path` is a message itself, `/channels/{c}/messages/{m}`, as a delete or edit names it.
#[must_use]
pub fn is_message_route(path: &str) -> bool {
   let path = path.split('?').next().unwrap_or(path);
   let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
   parts.len() == 4
      && parts[0] == "channels"
      && parts[2] == "messages"
      && parts[1].parse::<u64>().is_ok()
      && parts[3].parse::<u64>().is_ok()
}

/// Whether JSON text `text` names message `id` as a `message_id`, as a reply or forward does.
#[must_use]
pub fn references(text: &str, id: u64) -> bool {
   let wanted = format!("\"{id}\"");
   text.match_indices("\"message_id\"").any(|(at, key)| {
      let rest = text[at + key.len()..].trim_start();
      rest.strip_prefix(':').is_some_and(|value| value.trim_start().starts_with(&wanted))
   })
}

/// The channel a request path names: `/channels/{c}...`.
#[must_use]
pub fn path_channel(path: &str) -> Option<u64> {
   let path = path.split('?').next().unwrap_or(path);
   let mut parts = path.trim_start_matches('/').split('/');
   if parts.next() != Some("channels") {
      return None;
   }
   parts.next()?.parse().ok()
}

/// Adds `id` to the removed ids, the oldest going past `most`.
pub fn retire(retired: &mut Vec<u64>, id: u64, most: usize) {
   if retired.contains(&id) {
      return;
   }
   if retired.len() >= most {
      retired.remove(0);
   }
   retired.push(id);
}

/// Whether `path` reads a page of a channel's history.
#[must_use]
pub fn is_history(path: &str) -> bool {
   let path = path.split('?').next().unwrap_or(path);
   let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
   matches!(parts.as_slice(), ["channels", channel, "messages"] if channel.bytes().all(|b| b.is_ascii_digit()) && !channel.is_empty())
}

/// Remembers that `account` asked for `path`, the oldest going past `most`.
pub fn remember(pending: &mut Vec<(String, Option<u64>)>, path: String, account: Option<u64>, most: usize) {
   if pending.len() >= most {
      pending.remove(0);
   }
   pending.push((path, account));
}

/// The account that asked for `path`, taking one remembered request for it out; none when no
/// request for it was seen. Answers may come back out of order, so once requests for the same
/// path from different accounts are waiting together, no answer for that path can be told
/// apart: this one and every one still waiting give `Some(None)`.
pub fn take_pending(pending: &mut Vec<(String, Option<u64>)>, path: &str) -> Option<Option<u64>> {
   let at = pending.iter().position(|(asked, _)| asked == path)?;
   let account = pending.remove(at).1;
   let mixed = pending.iter().any(|(asked, other)| asked == path && *other != account);
   if !mixed {
      return Some(account);
   }
   for (asked, other) in pending.iter_mut() {
      if asked == path {
         *other = None;
      }
   }
   Some(None)
}

#[cfg(test)]
mod tests {
   use super::*;

   const HOUR: u64 = 3_600_000;

   #[test]
   fn ids_hold_their_time_and_never_match_discords() {
      let ms = 1_765_400_000_123;
      let id = fake_id(ms, 3);
      assert_eq!(id_ms(id), ms);
      assert_eq!(id & 0x3F_0000, FAKE_BITS);
      assert_ne!(fake_id(ms, 1), fake_id(ms, 2));
   }

   #[test]
   fn writes_times_like_discord() {
      assert_eq!(iso(0), "1970-01-01T00:00:00.000+00:00");
      assert_eq!(iso(1_462_015_105_796), "2016-04-30T11:18:25.796+00:00");
      assert_eq!(iso(1_709_208_000_000), "2024-02-29T12:00:00.000+00:00");
      assert_eq!(days_from_civil(2024, 2, 29), 19_782);
      assert_eq!(civil(19_782), (2024, 2, 29));
   }

   #[test]
   fn reads_when_it_was_sent() {
      let now = 1_765_400_000_000;
      assert_eq!(parse_when("", now, 0), Some(now));
      assert_eq!(parse_when("now", now, 0), Some(now));
      assert_eq!(parse_when("5m ago", now, 0), Some(now - 300_000));
      assert_eq!(parse_when("2 hours ago", now, 0), Some(now - 2 * HOUR));
      assert_eq!(parse_when("-30s", now, 0), Some(now - 30_000));
      assert_eq!(parse_when("+10m", now, 0), Some(now + 600_000));
      assert_eq!(parse_when("1d", now, 0), Some(now + 24 * HOUR));
      assert_eq!(parse_when("2026-11-20", now, 0), Some(1_795_132_800_000));
      assert_eq!(parse_when("2026-11-20 14:30", now, 0), Some(1_795_132_800_000 + 14 * HOUR + 1_800_000));
      // Pacific time, 8 hours behind: 14:30 there is 22:30 UTC.
      assert_eq!(parse_when("2026-11-20 14:30", now, -8 * 3600), Some(1_795_132_800_000 + 22 * HOUR + 1_800_000));
      assert_eq!(parse_when("nonsense", now, 0), None);
      assert_eq!(parse_when("25:00", now, 0), None);
   }

   #[test]
   fn a_clock_time_is_today_where_halo_is() {
      // 2025-12-10 21:00 UTC is 13:00 in Pacific time.
      let now = 1_765_400_400_000;
      assert_eq!(iso(now), "2025-12-10T21:00:00.000+00:00");
      let at = parse_when("09:15", now, -8 * 3600).unwrap();
      assert_eq!(iso(at), "2025-12-10T17:15:00.000+00:00");
   }

   #[test]
   fn builds_a_message() {
      let id = fake_id(DISCORD_EPOCH + 1000, 0);
      let json = message_json(id, 5, None, &unknown_author(7), "hi \"there\"\nyou");
      assert!(json.starts_with(&format!("{{\"id\":\"{id}\",\"channel_id\":\"5\",\"author\":{{\"id\":\"7\"")));
      assert!(json.contains("\"content\":\"hi \\\"there\\\"\\nyou\""));
      assert!(json.contains("\"timestamp\":\"2015-01-01T00:00:01.000+00:00\""));
      assert!(message_json(id, 5, Some(9), "{}", "").contains("\"guild_id\":\"9\","));
   }

   fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
      pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
   }

   #[test]
   fn fakes_go_where_the_page_covers() {
      let ids = [50, 40, 30];
      // The newest page, full: newer than its oldest.
      let newest = window(&query(&[("limit", "3")]), &ids);
      assert!(newest.holds(31) && newest.holds(99) && !newest.holds(29));
      // The newest page, all there is: everything.
      let all = window(&query(&[("limit", "50")]), &ids);
      assert!(all.holds(1) && all.holds(99));
      assert!(window(&query(&[]), &[]).holds(1));
      // An older page, full: between its oldest and the cursor.
      let older = window(&query(&[("before", "60"), ("limit", "3")]), &ids);
      assert!(older.holds(55) && older.holds(31) && !older.holds(60) && !older.holds(29));
      // The oldest page: everything before the cursor.
      let oldest = window(&query(&[("before", "60"), ("limit", "50")]), &ids);
      assert!(oldest.holds(1) && !oldest.holds(60));
      // Newer pages.
      let newer = window(&query(&[("after", "20"), ("limit", "3")]), &ids);
      assert!(newer.holds(21) && newer.holds(49) && !newer.holds(51) && !newer.holds(20));
      let newest_after = window(&query(&[("after", "20"), ("limit", "50")]), &ids);
      assert!(newest_after.holds(99));
      let around = window(&query(&[("around", "40"), ("limit", "50")]), &ids);
      assert!(around.holds(35) && !around.holds(51) && !around.holds(29));
      let empty_around = window(&query(&[("around", "40")]), &[]);
      assert!(!empty_around.holds(40) && !empty_around.holds(1) && !empty_around.holds(u64::MAX - 1));
   }

   #[test]
   fn merges_newest_first() {
      let real = vec![(30, "{\"id\":\"30\"}".to_owned()), (10, "{\"id\":\"10\"}".to_owned())];
      let fakes = vec![(20, "{\"id\":\"20\"}".to_owned()), (40, "{\"id\":\"40\"}".to_owned())];
      assert_eq!(
         merge(real, fakes),
         "[{\"id\":\"40\"},{\"id\":\"30\"},{\"id\":\"20\"},{\"id\":\"10\"}]"
      );
   }

   #[test]
   fn reads_paths() {
      assert_eq!(path_message("/channels/1/messages/2/ack"), Some(2));
      assert_eq!(path_message("/channels/1/messages/2/reactions/%F0%9F%91%8D/@me"), Some(2));
      assert_eq!(path_message("/channels/1/messages/2"), Some(2));
      assert_eq!(path_message("/channels/1/messages?limit=50"), None);
      assert_eq!(path_message("/channels/1/messages/search?content=a"), None);
      assert_eq!(path_message("/guilds/1/messages/2"), None);
      assert_eq!(path_message("/channels/1/messages/pins/7"), Some(7));
      assert_eq!(path_message("/channels/1/pins/8"), Some(8));
      assert_eq!(path_message("/channels/1/messages/pins?before=x"), None);
      assert_eq!(path_message("/channels/1/typing"), None);
      assert!(is_message_route("/channels/1/messages/2"));
      assert!(!is_message_route("/channels/1/messages/pins/2"));
      assert!(!is_message_route("/channels/1/pins/2"));
      assert!(!is_message_route("/channels/1/messages/2/reactions/x/@me"));
      assert!(references("{\"message_reference\":{\"message_id\" : \"42\"}}", 42));
      assert!(!references("{\"content\":\"42\"}", 42));
      assert!(!references("{\"message_id\":\"421\"}", 42));
      assert_eq!(path_channel("/channels/1/messages/2"), Some(1));
      assert_eq!(path_channel("/channels/1?x=2"), Some(1));
   }

   #[test]
   fn removed_ids_stay_retired_up_to_a_limit() {
      let mut retired = Vec::new();
      retire(&mut retired, 5, 2);
      retire(&mut retired, 5, 2);
      retire(&mut retired, 6, 2);
      retire(&mut retired, 7, 2);
      assert_eq!(retired, vec![6, 7]);
   }

   #[test]
   fn a_history_page_is_spliced_only_for_the_account_that_asked() {
      assert!(is_history("/channels/123/messages?limit=50"));
      assert!(!is_history("/channels/123/messages/456"));
      assert!(!is_history("/channels/abc/messages"));
      let mut pending = Vec::new();
      let page = "/channels/1/messages?limit=50";
      remember(&mut pending, page.to_owned(), Some(10), 4);
      remember(&mut pending, page.to_owned(), Some(10), 4);
      assert_eq!(take_pending(&mut pending, page), Some(Some(10)));
      assert_eq!(take_pending(&mut pending, page), Some(Some(10)));
      assert_eq!(take_pending(&mut pending, page), None);
      // Two accounts asked for the same page: neither answer can be told apart, in either order.
      remember(&mut pending, page.to_owned(), Some(10), 4);
      remember(&mut pending, page.to_owned(), Some(20), 4);
      assert_eq!(take_pending(&mut pending, page), Some(None));
      assert_eq!(take_pending(&mut pending, page), Some(None));
      assert_eq!(take_pending(&mut pending, page), None);
      remember(&mut pending, "a".to_owned(), None, 2);
      remember(&mut pending, "b".to_owned(), None, 2);
      remember(&mut pending, "c".to_owned(), None, 2);
      assert_eq!(take_pending(&mut pending, "a"), None);
   }
}
