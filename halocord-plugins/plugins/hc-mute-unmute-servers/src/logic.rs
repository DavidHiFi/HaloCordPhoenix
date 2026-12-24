//! Request bodies and small parsers for muting every server or private chat at once.

/// Which private chats the private-chat rows touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Private {
   Both,
   Dms,
   Groups,
}

/// The body for `PATCH /users/@me/guilds/{id}/settings`, the same one TestCord sends: muted for
/// good, no @everyone or role pings, only mentions, no phone pushes. Unmuting turns all of it back.
#[must_use]
pub fn guild_body(muted: bool) -> String {
   let config = if muted {
      r#"{"selected_time_window":-1,"end_time":null}"#
   } else {
      "null"
   };
   let notifications = if muted { 2 } else { 0 };
   format!(
      r#"{{"muted":{muted},"mute_config":{config},"suppress_everyone":{muted},"suppress_roles":{muted},"message_notifications":{notifications},"mobile_push":{push}}}"#,
      push = !muted
   )
}

/// The private chats to touch, from `(id, channel type)` pairs. Type 1 is a DM, 3 a group DM.
#[must_use]
pub fn pick_private(channels: &[(u64, u64)], target: Private) -> Vec<u64> {
   channels
      .iter()
      .filter(|&&(_, kind)| {
         match kind {
            1 => target != Private::Groups,
            3 => target != Private::Dms,
            _ => false,
         }
      })
      .map(|&(id, _)| id)
      .collect()
}

/// The body for `PATCH /users/@me/guilds/@me/settings` that mutes or unmutes each chat in `ids`.
/// `seconds` of -1 mutes until turned back on; anything else ends the mute that long after
/// `now_ms`.
#[must_use]
pub fn private_body(ids: &[u64], muted: bool, seconds: i64, now_ms: u64) -> String {
   let config = if !muted {
      "null".to_owned()
   } else if seconds < 0 {
      r#"{"selected_time_window":-1,"end_time":null}"#.to_owned()
   } else {
      let end = now_ms.saturating_add(seconds.unsigned_abs().saturating_mul(1000));
      format!(r#"{{"selected_time_window":{seconds},"end_time":"{}"}}"#, iso_utc(end))
   };
   let rows = ids
      .iter()
      .map(|id| format!(r#""{id}":{{"muted":{muted},"mute_config":{config}}}"#))
      .collect::<Vec<_>>()
      .join(",");
   format!(r#"{{"channel_overrides":{{{rows}}}}}"#)
}

/// A Unix time in milliseconds as `2026-12-11T09:30:00.000Z`.
#[must_use]
pub fn iso_utc(ms: u64) -> String {
   let secs = ms / 1000;
   let days = i64::try_from(secs / 86_400).unwrap_or(0);
   let rest = secs % 86_400;
   let (year, month, day) = civil(days);
   format!(
      "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
      rest / 3600,
      rest / 60 % 60,
      rest % 60,
      ms % 1000
   )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's method).
fn civil(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
   let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
   let year = yoe + era * 400 + i64::from(month <= 2);
   (year, month, day)
}

/// How long a 429 says to wait, in milliseconds, from its `retry_after` seconds. Capped at a
/// minute so one bad answer can't stall the run.
#[must_use]
pub fn retry_after_ms(body: &str) -> u32 {
   let Some(start) = body.find("\"retry_after\"") else {
      return 1000;
   };
   let tail = body[start + 13..].trim_start_matches([' ', ':']);
   let number = tail
      .chars()
      .take_while(|c| c.is_ascii_digit() || *c == '.')
      .collect::<String>();
   let secs = number.parse::<f64>().unwrap_or(1.0).clamp(0.0, 60.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=60000")]
   let ms = (secs * 1000.0).ceil() as u32;
   ms
}

/// "1 server" or "3 servers".
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn guild_bodies_match_testcord() {
      assert_eq!(
         guild_body(true),
         r#"{"muted":true,"mute_config":{"selected_time_window":-1,"end_time":null},"suppress_everyone":true,"suppress_roles":true,"message_notifications":2,"mobile_push":false}"#
      );
      assert_eq!(
         guild_body(false),
         r#"{"muted":false,"mute_config":null,"suppress_everyone":false,"suppress_roles":false,"message_notifications":0,"mobile_push":true}"#
      );
   }

   #[test]
   fn private_target_filters_by_type() {
      let chats = [(1, 1), (2, 3), (3, 0), (4, 1)];
      assert_eq!(pick_private(&chats, Private::Both), vec![1, 2, 4]);
      assert_eq!(pick_private(&chats, Private::Dms), vec![1, 4]);
      assert_eq!(pick_private(&chats, Private::Groups), vec![2]);
   }

   #[test]
   fn private_bodies() {
      assert_eq!(
         private_body(&[5, 6], false, 900, 0),
         r#"{"channel_overrides":{"5":{"muted":false,"mute_config":null},"6":{"muted":false,"mute_config":null}}}"#
      );
      assert_eq!(
         private_body(&[5], true, -1, 0),
         r#"{"channel_overrides":{"5":{"muted":true,"mute_config":{"selected_time_window":-1,"end_time":null}}}}"#
      );
      assert_eq!(
         private_body(&[5], true, 3600, 0),
         r#"{"channel_overrides":{"5":{"muted":true,"mute_config":{"selected_time_window":3600,"end_time":"1970-01-01T01:00:00.000Z"}}}}"#
      );
   }

   #[test]
   fn iso_dates() {
      assert_eq!(iso_utc(0), "1970-01-01T00:00:00.000Z");
      assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
      assert_eq!(iso_utc(1_796_995_800_123), "2026-12-11T13:30:00.123Z");
   }

   #[test]
   fn retry_after_reads_seconds() {
      assert_eq!(retry_after_ms(r#"{"message":"slow","retry_after":1.25,"global":false}"#), 1250);
      assert_eq!(retry_after_ms(r#"{"retry_after": 300}"#), 60_000);
      assert_eq!(retry_after_ms("nope"), 1000);
   }
}
