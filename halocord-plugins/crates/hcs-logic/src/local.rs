//! Messages that exist only on this client, fed to Discord as a gateway
//! `MESSAGE_CREATE` so they draw like a real one.

use crate::json::{
   object,
   string,
};

/// Discord's first second, 2015-01-01, in Unix milliseconds.
const EPOCH_MS: u64 = 1_420_070_400_000;

/// Only you can see this message.
pub const EPHEMERAL: u64 = 1 << 6;
/// Sent without a ping or sound.
pub const SILENT: u64 = 1 << 12;

/// A snowflake for `now_ms`, with `sequence` keeping two in one millisecond
/// apart.
#[must_use]
pub fn snowflake(now_ms: u64, sequence: u64) -> u64 {
   (now_ms.saturating_sub(EPOCH_MS) << 22) | (sequence & 0xFFF)
}

/// `now_ms` as the ISO 8601 time Discord puts in `timestamp`.
#[must_use]
pub fn iso_time(now_ms: u64) -> String {
   let secs = now_ms / 1000;
   let millis = now_ms % 1000;
   let days = i64::try_from(secs / 86_400).unwrap_or(0);
   let rest = secs % 86_400;
   let (year, month, day) = civil(days);
   format!(
      "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}+00:00",
      rest / 3600,
      rest % 3600 / 60,
      rest % 60
   )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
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

/// Who a local message looks like it came from.
pub struct Author<'a> {
   pub id:          u64,
   pub username:    &'a str,
   pub global_name: Option<&'a str>,
   pub avatar:      Option<&'a str>,
   pub bot:         bool,
}

/// A local message.
pub struct Local<'a> {
   pub id:       u64,
   pub channel:  u64,
   pub guild:    Option<u64>,
   pub author:   Author<'a>,
   pub content:  &'a str,
   pub flags:    u64,
   pub now_ms:   u64,
   /// The message this one answers, shown as a reply.
   pub reply_to: Option<u64>,
}

fn optional(text: Option<&str>) -> String {
   text.map_or_else(|| "null".to_owned(), string)
}

/// The `MESSAGE_CREATE` payload for `message`.
#[must_use]
pub fn message_create(message: &Local<'_>) -> String {
   let author = object([
      ("id", string(&message.author.id.to_string())),
      ("username", string(message.author.username)),
      ("global_name", optional(message.author.global_name)),
      ("avatar", optional(message.author.avatar)),
      ("discriminator", string("0")),
      ("bot", message.author.bot.to_string()),
   ]);
   let mut fields = vec![
      ("id", string(&message.id.to_string())),
      ("channel_id", string(&message.channel.to_string())),
      ("author", author),
      ("content", string(message.content)),
      ("timestamp", string(&iso_time(message.now_ms))),
      ("edited_timestamp", "null".to_owned()),
      ("tts", "false".to_owned()),
      ("mention_everyone", "false".to_owned()),
      ("mentions", "[]".to_owned()),
      ("mention_roles", "[]".to_owned()),
      ("attachments", "[]".to_owned()),
      ("embeds", "[]".to_owned()),
      ("pinned", "false".to_owned()),
      ("flags", message.flags.to_string()),
      ("nonce", string(&message.id.to_string())),
   ];
   if let Some(guild) = message.guild {
      fields.push(("guild_id", string(&guild.to_string())));
   }
   match message.reply_to {
      Some(reply) => {
         fields.push(("type", "19".to_owned()));
         fields.push((
            "message_reference",
            object([
               ("message_id", string(&reply.to_string())),
               ("channel_id", string(&message.channel.to_string())),
            ]),
         ));
      },
      None => fields.push(("type", "0".to_owned())),
   }
   object(fields)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn snowflakes_count_from_discords_epoch() {
      assert_eq!(snowflake(EPOCH_MS, 0), 0);
      assert_eq!(snowflake(EPOCH_MS + 1, 3), (1 << 22) | 3);
      assert!(snowflake(1_765_000_000_000, 0) > snowflake(1_764_999_999_999, 4095));
   }

   #[test]
   fn iso_times() {
      assert_eq!(iso_time(0), "1970-01-01T00:00:00.000+00:00");
      assert_eq!(iso_time(951_782_400_123), "2000-02-29T00:00:00.123+00:00");
      assert_eq!(iso_time(1_797_033_599_000), "2026-12-11T23:59:59.000+00:00");
   }

   #[test]
   fn builds_a_message() {
      let json = message_create(&Local {
         id:       9,
         channel:  8,
         guild:    None,
         author:   Author {
            id:          7,
            username:    "a\"b",
            global_name: None,
            avatar:      Some("hash"),
            bot:         false,
         },
         content:  "Joined <#5>",
         flags:    EPHEMERAL | SILENT,
         now_ms:   0,
         reply_to: Some(4),
      });
      assert!(json.contains(r#""username":"a\"b""#));
      assert!(json.contains(r#""global_name":null"#));
      assert!(json.contains(r#""flags":4160"#));
      assert!(json.contains(r#""type":19"#));
      assert!(json.contains(r#""message_reference":{"message_id":"4","channel_id":"8"}"#));
   }
}
