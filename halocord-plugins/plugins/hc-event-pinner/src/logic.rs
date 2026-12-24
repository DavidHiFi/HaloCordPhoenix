//! Event Pinner's pure parts: snapshots of a server event, when a recreated one starts, the
//! request bodies, which edits to undo, and the loop guards.

pub const SCHEDULED: u32 = 1;
pub const COMPLETED: u32 = 3;
pub const CANCELED: u32 = 4;
pub const EXTERNAL: u32 = 3;

pub const HOUR: u64 = 3_600_000;
/// Discord refuses a start time closer than this.
pub const MIN_LEAD: u64 = 45_000;
pub const LOOP_WINDOW: u64 = 60_000;
/// Recreations of one event inside the window before it pauses.
pub const LOOP_LIMIT: usize = 4;
/// Reverts of one event inside the window before protection turns off.
pub const REVERT_LIMIT: usize = 5;
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// What a pinned event looks like, kept so it can be made again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
   pub name:        String,
   pub description: Option<String>,
   /// Unix ms.
   pub start:       Option<u64>,
   pub end:         Option<u64>,
   pub privacy:     u32,
   /// 1 stage, 2 voice channel, 3 somewhere else.
   pub kind:        u32,
   pub channel:     Option<u64>,
   pub location:    Option<String>,
   /// The cover's hash on Discord's servers.
   pub image:       Option<String>,
   /// Discord's recurrence rule, as JSON text.
   pub recurrence:  Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
   pub start:   u64,
   pub end:     Option<u64>,
   pub shifted: bool,
}

/// When a recreated event runs: its own times, or moved `shift_minutes` ahead when its start
/// has passed, keeping its length.
#[must_use]
pub fn schedule(snap: &Snapshot, now: u64, shift_minutes: u64) -> Schedule {
   let shift = (shift_minutes * 60_000).max(MIN_LEAD);
   let length = match (snap.start, snap.end) {
      (Some(start), Some(end)) if end > start => Some(end - start),
      _ => None,
   };
   let (start, shifted) = match snap.start {
      Some(start) if start >= now + MIN_LEAD => (start, false),
      _ => (now + shift, true),
   };
   let mut end = if shifted && snap.end.is_some() { Some(start + length.unwrap_or(HOUR)) } else { snap.end };
   if end.is_some_and(|end| end <= start) {
      end = Some(start + length.unwrap_or(HOUR));
   }
   if end.is_none() && snap.kind == EXTERNAL {
      end = Some(start + HOUR);
   }
   Schedule {
      start,
      end,
      shifted,
   }
}

/// A JSON string.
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

/// The first `max` characters.
#[must_use]
pub fn clip(text: &str, max: usize) -> String {
   text.chars().take(max).collect()
}

#[must_use]
pub fn object(fields: &[(&str, String)]) -> String {
   let inner: Vec<String> = fields.iter().map(|(key, value)| format!("{}:{value}", quoted(key))).collect();
   format!("{{{}}}", inner.join(","))
}

fn optional(text: Option<&str>) -> String {
   text.map_or_else(|| "null".to_owned(), quoted)
}

fn place(snap: &Snapshot) -> Vec<(&'static str, String)> {
   if snap.kind == EXTERNAL {
      let location = snap.location.as_deref().filter(|text| !text.trim().is_empty()).unwrap_or("TBA");
      vec![
         ("channel_id", "null".to_owned()),
         ("entity_metadata", object(&[("location", quoted(&clip(location, 100)))])),
      ]
   } else {
      vec![("channel_id", optional(snap.channel.map(|id| id.to_string()).as_deref()))]
   }
}

/// The body that creates the event again. `full` adds the cover and the recurrence, which a
/// retry leaves out when Discord refuses them.
#[must_use]
pub fn create_body(snap: &Snapshot, at: Schedule, cover: Option<&str>, recurrence: Option<&str>, full: bool) -> String {
   let mut fields = vec![
      ("name", quoted(&clip(&snap.name, 100))),
      ("privacy_level", snap.privacy.max(2).to_string()),
      ("entity_type", snap.kind.to_string()),
      ("scheduled_start_time", quoted(&iso(at.start))),
   ];
   if let Some(text) = snap.description.as_deref().filter(|text| !text.is_empty()) {
      fields.push(("description", quoted(&clip(text, 1000))));
   }
   if let Some(end) = at.end {
      fields.push(("scheduled_end_time", quoted(&iso(end))));
   }
   fields.extend(place(snap));
   if full {
      if let Some(cover) = cover {
         fields.push(("image", quoted(cover)));
      }
      if let Some(rule) = recurrence {
         fields.push(("recurrence_rule", rule.to_owned()));
      }
   }
   object(&fields)
}

fn tidy(text: Option<&str>) -> String {
   text.unwrap_or_default().replace("\r\n", "\n").trim().to_owned()
}

/// Discord rounds times to whole seconds.
fn moved(a: Option<u64>, b: Option<u64>) -> bool {
   match (a, b) {
      (Some(a), Some(b)) => a.abs_diff(b) >= 1000,
      (a, b) => a != b,
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revert {
   pub patch:  String,
   pub fields: Vec<&'static str>,
}

/// What to send back to undo an edit from `now` to `saved`. `cover` is the saved cover as a data
/// link, when it was kept. Times and places only revert while the event has not started.
#[must_use]
pub fn plan_revert(now_seen: &Snapshot, status: u32, saved: &Snapshot, cover: Option<&str>, now: u64) -> Option<Revert> {
   let mut patch = Vec::new();
   let mut fields = Vec::new();
   if now_seen.name != saved.name {
      patch.push(("name", quoted(&clip(&saved.name, 100))));
      fields.push("name");
   }
   if tidy(now_seen.description.as_deref()) != tidy(saved.description.as_deref()) {
      patch.push(("description", optional(saved.description.as_deref())));
      fields.push("description");
   }
   if now_seen.image != saved.image {
      match (cover, &saved.image) {
         (Some(cover), _) => {
            patch.push(("image", quoted(cover)));
            fields.push("cover");
         },
         (None, None) => {
            patch.push(("image", "null".to_owned()));
            fields.push("cover");
         },
         _ => {},
      }
   }
   if status == SCHEDULED {
      let external = saved.kind == EXTERNAL;
      let future = saved.start.is_some_and(|start| start >= now + MIN_LEAD);
      let place_moved = now_seen.kind != saved.kind
         || if external {
            tidy(now_seen.location.as_deref()) != tidy(saved.location.as_deref())
         } else {
            now_seen.channel != saved.channel
         };
      let time_moved = future && (moved(now_seen.start, saved.start) || moved(now_seen.end, saved.end));
      let undo_place = place_moved && (!external || future);
      if undo_place {
         patch.push(("entity_type", saved.kind.to_string()));
         patch.extend(place(saved));
         if !external {
            patch.push(("entity_metadata", "null".to_owned()));
         }
         fields.push(if now_seen.kind != saved.kind {
            "type"
         } else if external {
            "location"
         } else {
            "channel"
         });
      }
      if time_moved || (undo_place && external) {
         if let Some(start) = saved.start {
            patch.push(("scheduled_start_time", quoted(&iso(start))));
         }
         patch.push(("scheduled_end_time", optional(saved.end.map(iso).as_deref())));
         if time_moved {
            fields.push("time");
         }
      }
   }
   (!fields.is_empty()).then(|| Revert {
      patch: object(&patch),
      fields,
   })
}

/// Records a try at `now` and says whether it is allowed: false once `limit` tries landed inside
/// the window.
pub fn allow(hits: &mut Vec<u64>, now: u64, limit: usize) -> bool {
   hits.retain(|at| now.saturating_sub(*at) < LOOP_WINDOW);
   if hits.len() >= limit {
      return false;
   }
   hits.push(now);
   true
}

#[must_use]
pub const fn snowflake_time(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

#[must_use]
pub const fn ended(status: u32) -> bool {
   status == COMPLETED || status == CANCELED
}

/// Days since 1970-01-01 for a calendar date.
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year - era * 400;
   let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Unix ms from Discord's ISO 8601 times, like `2026-12-11T09:30:00.123000+00:00` or `...Z`.
#[must_use]
pub fn parse_iso(text: &str) -> Option<u64> {
   let bytes = text.as_bytes();
   let number = |from: usize, len: usize| -> Option<i64> {
      let part = text.get(from..from + len)?;
      part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
   };
   if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || !matches!(bytes.get(10), Some(b'T' | b' ')) {
      return None;
   }
   let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
   let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
   let mut at = 19;
   let mut millis = 0;
   if bytes.get(at) == Some(&b'.') {
      at += 1;
      let digits = bytes[at..].iter().take_while(|b| b.is_ascii_digit()).count();
      let frac = &text[at..at + digits];
      millis = format!("{frac:0<3}").get(..3)?.parse().ok()?;
      at += digits;
   }
   let offset = match bytes.get(at) {
      None | Some(b'Z' | b'z') => 0,
      Some(sign @ (b'+' | b'-')) => {
         let minutes = number(at + 1, 2)? * 60 + number(at + 4, 2)?;
         if *sign == b'+' { minutes } else { -minutes }
      },
      _ => return None,
   };
   let days = days_from_civil(year, month, day);
   let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset * 60;
   u64::try_from(seconds * 1000 + millis).ok()
}

#[expect(clippy::cast_possible_wrap, reason = "times are far below i64::MAX")]
fn split(ms: u64) -> (i64, i64, i64, i64, i64, i64, i64) {
   let total = (ms / 1000) as i64;
   let (year, month, day) = civil_from_days(total.div_euclid(86_400));
   let rest = total.rem_euclid(86_400);
   (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60, (ms % 1000) as i64)
}

/// ISO 8601 in UTC, as Discord takes it.
#[must_use]
pub fn iso(ms: u64) -> String {
   let (year, month, day, hour, minute, second, millis) = split(ms);
   format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// A date and time to read, shifted by `offset_minutes` from UTC.
#[must_use]
pub fn readable(ms: u64, offset_minutes: i64) -> String {
   let shifted = ms.saturating_add_signed(offset_minutes * 60_000);
   let (year, month, day, hour, minute, ..) = split(shifted);
   const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
   let name = usize::try_from(month - 1).ok().and_then(|at| MONTHS.get(at)).unwrap_or(&"?");
   format!("{day} {name} {year}, {hour:02}:{minute:02}")
}

/// The UTC offset label, like `UTC+11` or `UTC-3:30`.
#[must_use]
pub fn zone(offset_minutes: i64) -> String {
   match (offset_minutes / 60, offset_minutes.abs() % 60) {
      (0, 0) => "UTC".to_owned(),
      (hours, 0) => format!("UTC{hours:+}"),
      (hours, minutes) => {
         let sign = if offset_minutes < 0 { '-' } else { '+' };
         format!("UTC{sign}{}:{minutes:02}", hours.abs())
      },
   }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for at in 0..4 {
         if at <= chunk.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * at) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn snap() -> Snapshot {
      Snapshot {
         name: "Movie night".to_owned(),
         start: Some(10 * HOUR),
         end: Some(12 * HOUR),
         privacy: 2,
         kind: EXTERNAL,
         location: Some("The lounge".to_owned()),
         ..Snapshot::default()
      }
   }

   #[test]
   fn times_round_trip() {
      assert_eq!(parse_iso("1970-01-01T00:00:00+00:00"), Some(0));
      assert_eq!(parse_iso("2026-12-11T09:30:00.123000+00:00"), Some(1_796_981_400_123));
      assert_eq!(parse_iso("2026-12-11T20:30:00+11:00"), parse_iso("2026-12-11T09:30:00Z"));
      assert_eq!(iso(1_796_981_400_123), "2026-12-11T09:30:00.123Z");
      assert_eq!(parse_iso(&iso(1_709_164_800_000)), Some(1_709_164_800_000));
      assert_eq!(parse_iso("not a time"), None);
      assert_eq!(readable(1_796_981_400_123, 660), "11 Dec 2026, 20:30");
      assert_eq!(zone(660), "UTC+11");
      assert_eq!(zone(-210), "UTC-3:30");
      assert_eq!(zone(0), "UTC");
   }

   #[test]
   fn schedules_keep_length_and_shift_late_starts() {
      let s = snap();
      assert_eq!(schedule(&s, 0, 15), Schedule {
         start:   10 * HOUR,
         end:     Some(12 * HOUR),
         shifted: false,
      });
      let late = schedule(&s, 11 * HOUR, 15);
      assert!(late.shifted);
      assert_eq!(late.start, 11 * HOUR + 15 * 60_000);
      assert_eq!(late.end, Some(late.start + 2 * HOUR));
      let open = Snapshot {
         end: None,
         ..s
      };
      assert_eq!(schedule(&open, 0, 15).end, Some(11 * HOUR));
   }

   #[test]
   fn bodies_and_reverts() {
      let s = snap();
      let body = create_body(&s, schedule(&s, 0, 15), Some("data:x"), None, false);
      assert!(body.starts_with("{\"name\":\"Movie night\",\"privacy_level\":2,\"entity_type\":3"));
      assert!(body.contains("\"entity_metadata\":{\"location\":\"The lounge\"}"));
      assert!(!body.contains("data:x"));
      assert!(plan_revert(&s, SCHEDULED, &s, None, 0).is_none());
      let renamed = Snapshot {
         name: "Hijacked".to_owned(),
         start: Some(20 * HOUR),
         ..s.clone()
      };
      let plan = plan_revert(&renamed, SCHEDULED, &s, None, 0).unwrap();
      assert_eq!(plan.fields, vec!["name", "time"]);
      assert!(plan.patch.contains("\"scheduled_start_time\":\"1970-01-01T10:00:00.000Z\""));
      // Once started, only the name comes back.
      assert_eq!(plan_revert(&renamed, 2, &s, None, 0).unwrap().fields, vec!["name"]);
   }

   #[test]
   fn loops_and_helpers() {
      let mut hits = Vec::new();
      for at in 0..4 {
         assert!(allow(&mut hits, at, LOOP_LIMIT));
      }
      assert!(!allow(&mut hits, 5, LOOP_LIMIT));
      assert!(allow(&mut hits, LOOP_WINDOW + 10, LOOP_LIMIT));
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(quoted("a\"b\n"), "\"a\\\"b\\n\"");
      assert_eq!(snowflake_time(175_928_847_299_117_063), 1_462_015_105_796);
   }
}
