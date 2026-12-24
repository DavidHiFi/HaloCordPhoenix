//! The exported text itself, kept free of the SDK so it tests on the host.
//! Phoenix has no save-with-dialog that also hands back the path, so the
//! original's open-after-export setting has no door here and is left out.

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;
const DAY_MS: i128 = 86_400_000;

/// Unix milliseconds `id` was made at.
pub fn sent_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

fn date_parts(ms: u64, offset_minutes: i32) -> (i64, u32, u32, u32, u32, u32) {
   let local = i128::from(ms) + i128::from(offset_minutes) * 60_000;
   let days = local.div_euclid(DAY_MS);
   let within = local.rem_euclid(DAY_MS);
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let day_of_era = shifted.rem_euclid(146_097);
   let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let mut year = year_of_era + era * 400;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_prime = (5 * day_of_year + 2) / 153;
   let day = u32::try_from(day_of_year - (153 * month_prime + 2) / 5 + 1).unwrap_or(1);
   let month = u32::try_from(month_prime + if month_prime < 10 { 3 } else { -9 }).unwrap_or(1);
   if month <= 2 {
      year += 1;
   }
   (
      i64::try_from(year).unwrap_or(0),
      month,
      day,
      u32::try_from(within / 3_600_000).unwrap_or(0),
      u32::try_from(within / 60_000 % 60).unwrap_or(0),
      u32::try_from(within / 1000 % 60).unwrap_or(0),
   )
}

/// The local time the way the web original wrote it: `6/1/2024, 3:34:21 PM`.
#[must_use]
pub fn local_time(ms: u64, offset_minutes: i32) -> String {
   let (year, month, day, hour, minute, second) = date_parts(ms, offset_minutes);
   let half = if hour < 12 { "AM" } else { "PM" };
   let hour = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{month}/{day}/{year}, {hour}:{minute:02}:{second:02} {half}")
}

/// `message-<id>-<yyyy-mm-dd>.txt` in UTC, as the original named the file.
#[must_use]
pub fn file_name(id: u64, ms: u64) -> String {
   let (year, month, day, ..) = date_parts(ms, 0);
   format!("message-{id}-{year:04}-{month:02}-{day:02}.txt")
}

/// One message as the original's text file: a `[time] name: content` line,
/// then its files and link previews when it has any. Embeds are
/// (title, description, url), any of them empty.
#[must_use]
pub fn format_message(
   ms: u64,
   offset_minutes: i32,
   username: &str,
   content: &str,
   attachments: &[(String, String)],
   embeds: &[(String, String, String)],
) -> String {
   let mut out = format!("[{}] {}: {}", local_time(ms, offset_minutes), username, content);
   if !attachments.is_empty() {
      out += "\n  Attachments:";
      for (name, url) in attachments {
         out += &format!("\n    - {name} ({url})");
      }
   }
   if !embeds.is_empty() {
      out += "\n  Embeds:";
      for (title, description, url) in embeds {
         if !title.is_empty() {
            out += &format!("\n    Title: {title}");
         }
         if !description.is_empty() {
            out += &format!("\n    Description: {description}");
         }
         if !url.is_empty() {
            out += &format!("\n    URL: {url}");
         }
      }
   }
   out
}

/// `text` safe to sit inside a JSON string.
fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      match ch {
         '"' => out += "\\\"",
         '\\' => out += "\\\\",
         '\n' => out += "\\n",
         '\r' => out += "\\r",
         '\t' => out += "\\t",
         ch if (ch as u32) < 0x20 => out += &format!("\\u{:04x}", ch as u32),
         ch => out.push(ch),
      }
   }
   out
}

/// A username with its old-style number after a `#`, when it still has one.
#[must_use]
pub fn tag(username: &str, discriminator: Option<&str>) -> String {
   match discriminator {
      Some(number) if !number.is_empty() && number != "0" => format!("{username}#{number}"),
      _ => username.to_owned(),
   }
}

/// The contacts lists as one JSON object, in the original's key order.
/// Each row is (Discord relationship type, username, discriminator): 1 is a
/// friend, 2 blocked, 3 an incoming request, 4 an outgoing one. An old-style
/// discriminator other than "0" is kept after a `#`, as the original did.
#[must_use]
pub fn contacts_json(rows: &[(u64, String, String)]) -> String {
   const KEYS: [(u64, &str); 4] = [
      (1, "friendsAdded"),
      (2, "blockedUsers"),
      (3, "incomingFriendRequests"),
      (4, "outgoingFriendRequests"),
   ];
   let mut out = String::from("{");
   for (index, (kind, key)) in KEYS.iter().enumerate() {
      if index > 0 {
         out.push(',');
      }
      out += &format!("\"{key}\":[");
      let mut first = true;
      for (_row_kind, username, discriminator) in rows.iter().filter(|(row_kind, ..)| row_kind == kind) {
         if !first {
            out.push(',');
         }
         first = false;
         out += &format!("\"{}", escape(username));
         if !discriminator.is_empty() && discriminator != "0" {
            out += &format!("#{discriminator}");
         }
         out.push('"');
      }
      out.push(']');
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   /// 2024-06-01 15:34:21.250 UTC.
   const MS: u64 = 1_717_256_061_250;

   #[test]
   fn writes_the_message_lines() {
      assert_eq!(
         format_message(MS, 0, "someone", "hello there", &[], &[]),
         "[6/1/2024, 3:34:21 PM] someone: hello there"
      );
      let attachments = vec![("photo.png".to_owned(), "https://cdn.example/photo.png".to_owned())];
      let embeds = vec![("".to_owned(), "About things".to_owned(), "https://example.com".to_owned())];
      assert_eq!(
         format_message(MS, 600, "someone", "look", &attachments, &embeds),
         "[6/2/2024, 1:34:21 AM] someone: look\n  Attachments:\n    - photo.png (https://cdn.example/photo.png)\n  Embeds:\n    Description: About things\n    URL: https://example.com"
      );
   }

   #[test]
   fn names_files_by_day() {
      assert_eq!(file_name(42, MS), "message-42-2024-06-01.txt");
      assert_eq!((sent_ms((MS - DISCORD_EPOCH) << 22)), MS);
   }

   #[test]
   fn groups_contacts_by_kind() {
      let rows = vec![
         (1, "amy".to_owned(), "0".to_owned()),
         (2, "bob".to_owned(), "1234".to_owned()),
         (3, "cid \"the\" fox".to_owned(), String::new()),
         (9, "ignored".to_owned(), "0".to_owned()),
      ];
      assert_eq!(
         contacts_json(&rows),
         "{\"friendsAdded\":[\"amy\"],\"blockedUsers\":[\"bob#1234\"],\"incomingFriendRequests\":[\"cid \\\"the\\\" fox\"],\"outgoingFriendRequests\":[]}"
      );
   }
}
