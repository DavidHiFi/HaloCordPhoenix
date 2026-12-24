//! The parts of Mute All Servers that need no host: which servers to touch, what to send and how
//! long to wait.

/// How loud a muted server still is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
   Nothing,
   Mentions,
   All,
}

impl Level {
   /// Discord's `message_notifications` number.
   #[must_use]
   pub const fn code(self) -> u8 {
      match self {
         Self::All => 0,
         Self::Mentions => 1,
         Self::Nothing => 2,
      }
   }
}

/// What every server's notification settings become.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mute {
   pub suppress_everyone: bool,
   pub suppress_roles:    bool,
   pub level:             Level,
   pub mobile_push:       bool,
}

/// The body for `PATCH /users/@me/guilds/{id}/settings`: muted with no end, as the original sent.
#[must_use]
pub fn settings_body(mute: Mute) -> String {
   format!(
      "{{\"muted\":true,\"mute_config\":{{\"selected_time_window\":-1,\"end_time\":null}},\
       \"suppress_everyone\":{},\"suppress_roles\":{},\"message_notifications\":{},\
       \"mobile_push\":{}}}",
      mute.suppress_everyone,
      mute.suppress_roles,
      mute.level.code(),
      mute.mobile_push
   )
}

/// The body that puts a server back to Discord's defaults, as the original's unmute sent.
pub const UNMUTE_BODY: &str = "{\"muted\":false,\"mute_config\":null,\"suppress_everyone\":false,\
                               \"suppress_roles\":false,\"message_notifications\":0,\
                               \"mobile_push\":true}";

/// Which private chats the private-chat rows touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Private {
   Both,
   Dms,
   Groups,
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

/// "1 server" or "3 servers".
#[must_use]
pub fn counted(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

/// The body for the client's `ack_guilds` command.
#[must_use]
pub fn ack_body(guilds: &[u64]) -> String {
   let ids: Vec<String> = guilds.iter().map(|id| format!("\"{id}\"")).collect();
   format!("{{\"guild_ids\":[{}]}}", ids.join(","))
}

/// The body for `POST /read-states/ack-bulk`, one entry per channel and its newest message.
#[must_use]
pub fn ack_bulk_body(channels: &[(u64, u64)]) -> String {
   let entries: Vec<String> = channels
      .iter()
      .map(|(channel, message)| {
         format!("{{\"channel_id\":\"{channel}\",\"message_id\":\"{message}\",\"read_state_type\":0}}")
      })
      .collect();
   format!("{{\"read_states\":[{}]}}", entries.join(","))
}

/// Reads a list of server ids typed by hand, split by commas, spaces or new lines.
#[must_use]
pub fn id_list(text: &str) -> Vec<u64> {
   text
      .split(|c: char| c == ',' || c.is_whitespace())
      .filter_map(|part| part.trim().parse().ok())
      .filter(|id| *id != 0)
      .collect()
}

/// The servers to change: each once, in the order given, leaving out the skipped ones.
#[must_use]
pub fn targets(guilds: &[u64], skip: &[u64]) -> Vec<u64> {
   let mut out: Vec<u64> = Vec::with_capacity(guilds.len());
   for id in guilds {
      if *id != 0 && !skip.contains(id) && !out.contains(id) {
         out.push(*id);
      }
   }
   out
}

/// How long to wait before trying again after Discord says "slow down": its own `retry_after`
/// seconds, kept between a quarter second and a minute.
#[must_use]
pub fn backoff_ms(retry_after_seconds: Option<f64>, fallback_ms: u32) -> u32 {
   let wanted = retry_after_seconds.map_or(f64::from(fallback_ms), |seconds| seconds * 1000.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let ms = wanted.clamp(250.0, 60_000.0).ceil() as u32;
   ms
}

/// The note shown when unmuting ends.
#[must_use]
pub fn unmute_summary(done: usize, failed: usize) -> String {
   match (done, failed) {
      (0, 0) => "No servers to unmute".to_owned(),
      (n, 0) => format!("Unmuted {}", counted(n, "server")),
      (n, f) => format!("Unmuted {}, {f} failed", counted(n, "server")),
   }
}

/// The note shown when the run ends.
#[must_use]
pub fn summary(muted: usize, failed: usize, read: bool, dms_skipped: bool) -> String {
   let mut text = match (muted, failed) {
      (0, 0) => "No servers to mute".to_owned(),
      (n, 0) => format!("Muted {n} server{}", plural(n)),
      (n, f) => format!("Muted {n} server{}, {f} failed", plural(n)),
   };
   if read {
      text.push_str(" and marked them read");
   }
   if dms_skipped {
      text.push_str(" (direct messages were left unread)");
   }
   text
}

const fn plural(n: usize) -> &'static str {
   if n == 1 { "" } else { "s" }
}

/// Reads a snowflake written as text or a number.
#[must_use]
pub fn snowflake(text: &str) -> Option<u64> {
   text.trim().trim_matches('"').parse().ok().filter(|id| *id != 0)
}

/// A number setting as a whole count or milliseconds, kept between `min` and `max`.
#[must_use]
pub fn whole(value: f64, min: u32, max: u32) -> u32 {
   if value.is_nan() {
      return min;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let n = value.round().clamp(f64::from(min), f64::from(max)) as u32;
   n
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_whole_numbers() {
      assert_eq!(whole(2.6, 0, 10), 3);
      assert_eq!(whole(-5.0, 1, 10), 1);
      assert_eq!(whole(1e12, 0, 600), 600);
      assert_eq!(whole(f64::NAN, 4, 9), 4);
   }

   const MUTE: Mute = Mute {
      suppress_everyone: true,
      suppress_roles:    true,
      level:             Level::Nothing,
      mobile_push:       false,
   };

   #[test]
   fn writes_the_original_settings() {
      assert_eq!(
         settings_body(MUTE),
         "{\"muted\":true,\"mute_config\":{\"selected_time_window\":-1,\"end_time\":null},\
          \"suppress_everyone\":true,\"suppress_roles\":true,\"message_notifications\":2,\
          \"mobile_push\":false}"
      );
      let loud = Mute {
         level: Level::All,
         mobile_push: true,
         ..MUTE
      };
      assert!(settings_body(loud).contains("\"message_notifications\":0"));
      assert!(settings_body(loud).contains("\"mobile_push\":true"));
      assert_eq!(Level::Mentions.code(), 1);
   }

   #[test]
   fn writes_the_read_bodies() {
      assert_eq!(ack_body(&[11, 22]), "{\"guild_ids\":[\"11\",\"22\"]}");
      assert_eq!(ack_body(&[]), "{\"guild_ids\":[]}");
      assert_eq!(
         ack_bulk_body(&[(5, 9)]),
         "{\"read_states\":[{\"channel_id\":\"5\",\"message_id\":\"9\",\"read_state_type\":0}]}"
      );
   }

   #[test]
   fn picks_the_servers() {
      assert_eq!(id_list("12, 34\n56 x 0"), vec![12, 34, 56]);
      assert_eq!(targets(&[1, 2, 2, 3, 0], &[3]), vec![1, 2]);
      assert!(targets(&[], &[]).is_empty());
   }

   #[test]
   fn waits_sensibly() {
      assert_eq!(backoff_ms(Some(7.0), 500), 7000);
      assert_eq!(backoff_ms(Some(0.01), 500), 250);
      assert_eq!(backoff_ms(Some(500.0), 500), 60_000);
      assert_eq!(backoff_ms(None, 1500), 1500);
   }

   #[test]
   fn sums_up() {
      assert_eq!(summary(0, 0, false, false), "No servers to mute");
      assert_eq!(summary(1, 0, true, false), "Muted 1 server and marked them read");
      assert_eq!(
         summary(4, 2, false, true),
         "Muted 4 servers, 2 failed (direct messages were left unread)"
      );
   }

   #[test]
   fn reads_ids() {
      assert_eq!(snowflake("\"123\""), Some(123));
      assert_eq!(snowflake("0"), None);
      assert_eq!(snowflake("x"), None);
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
   fn unmutes() {
      assert_eq!(
         UNMUTE_BODY,
         r#"{"muted":false,"mute_config":null,"suppress_everyone":false,"suppress_roles":false,"message_notifications":0,"mobile_push":true}"#
      );
      assert_eq!(unmute_summary(0, 0), "No servers to unmute");
      assert_eq!(unmute_summary(1, 0), "Unmuted 1 server");
      assert_eq!(unmute_summary(3, 1), "Unmuted 3 servers, 1 failed");
   }
}
