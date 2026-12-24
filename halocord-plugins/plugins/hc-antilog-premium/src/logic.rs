//! The parts of Antilog Premium that need no host: bodies, counts, colours and paging.

/// Discord's flag for a message that pings nobody.
pub const SUPPRESS_NOTIFICATIONS: u32 = 4096;

/// The most messages one page of history holds.
pub const PAGE: usize = 100;

/// The colour used when the setting isn't a colour.
pub const DEFAULT_ACCENT: &str = "#ed4245";

/// How a message is deleted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
   /// Edit it to the replacement, wait, then delete it, so loggers keep only the replacement.
   GhostEdit,
   /// Delete it at once.
   Direct,
   /// Send the replacement with the message's id as its nonce, delete the original, then the
   /// replacement.
   Nonce,
}

/// Writes `text` as a JSON string, quotes included.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The replacement text, never empty, since Discord refuses an empty edit.
#[must_use]
pub fn replacement(setting: &str) -> &str {
   if setting.trim().is_empty() {
      "\u{2093}"
   } else {
      setting
   }
}

/// The body for the ghost edit.
#[must_use]
pub fn edit_body(replacement: &str) -> String {
   format!("{{\"content\":{}}}", quote(replacement))
}

/// The body for a replacement message sent under the original's id.
#[must_use]
pub fn nonce_body(replacement: &str, original: u64, quiet: bool) -> String {
   let flags = if quiet { SUPPRESS_NOTIFICATIONS } else { 0 };
   format!(
      "{{\"content\":{},\"nonce\":\"{original}\",\"flags\":{flags},\"tts\":false}}",
      quote(replacement)
   )
}

/// How many messages a purge may delete: what was asked, kept between 1 and the setting's cap.
#[must_use]
pub fn purge_count(asked: i64, cap: u32) -> usize {
   let cap = usize::try_from(cap.clamp(1, 999_999)).unwrap_or(1);
   usize::try_from(asked).map_or(0, |asked| asked.min(cap))
}

/// The page path for history before `before`.
#[must_use]
pub fn page_path(channel: u64, before: Option<u64>) -> String {
   match before {
      Some(before) => format!("/channels/{channel}/messages?limit={PAGE}&before={before}"),
      None => format!("/channels/{channel}/messages?limit={PAGE}"),
   }
}

/// One message in a page of history: its id and its author's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
   pub id: u64,
   pub author: u64,
}

/// Adds `me`'s messages from one page to `found`, stopping at `want`. Returns where the next
/// page starts, or `None` when there is no more history.
pub fn take_mine(page: &[Entry], me: u64, want: usize, found: &mut Vec<u64>) -> Option<u64> {
   for entry in page {
      if found.len() >= want {
         return None;
      }
      if entry.author == me {
         found.push(entry.id);
      }
   }
   if found.len() >= want || page.len() < PAGE {
      return None;
   }
   page.last().map(|entry| entry.id)
}

/// A `#rrggbb` colour, else the default.
#[must_use]
pub fn accent(setting: &str) -> String {
   let text = setting.trim();
   let hex = text.strip_prefix('#').unwrap_or(text);
   if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
      format!("#{}", hex.to_ascii_lowercase())
   } else {
      DEFAULT_ACCENT.to_owned()
   }
}

/// A bin icon filled with `color`.
#[must_use]
pub fn trash_svg(color: &str) -> String {
   format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"{}\" \
       d=\"M15 3.999V2H9v1.999H3v2h18v-2h-6zM5 6.999v13c0 1.1.9 2 2 2h10c1.1 0 2-.9 2-2v-13H5z\
       m6 11H9v-7h2v7zm4 0h-2v-7h2v7z\"/></svg>",
      accent(color)
   )
}

/// What the purge says when it ends.
#[must_use]
pub fn purge_summary(deleted: usize, failed: usize) -> String {
   match (deleted, failed) {
      (0, 0) => "No messages found to delete.".to_owned(),
      (n, 0) => format!("Successfully silently deleted {n} message(s)."),
      (n, f) => format!("Silently deleted {n} message(s); {f} could not be deleted."),
   }
}

/// How long to wait before trying again after Discord says "slow down".
#[must_use]
pub fn backoff_ms(retry_after_seconds: Option<f64>) -> u32 {
   let wanted = retry_after_seconds.map_or(1000.0, |seconds| seconds * 1000.0);
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped first"
   )]
   let ms = wanted.clamp(250.0, 60_000.0).ceil() as u32;
   ms
}

/// A number setting as a whole count or milliseconds, kept between `min` and `max`.
#[must_use]
pub fn whole(value: f64, min: u32, max: u32) -> u32 {
   if value.is_nan() {
      return min;
   }
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped first"
   )]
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

   #[test]
   fn writes_the_bodies() {
      assert_eq!(edit_body("\u{2093}"), "{\"content\":\"\u{2093}\"}");
      assert_eq!(
         nonce_body("x\"", 77, true),
         "{\"content\":\"x\\\"\",\"nonce\":\"77\",\"flags\":4096,\"tts\":false}"
      );
      assert_eq!(
         nonce_body("** **", 8, false),
         "{\"content\":\"** **\",\"nonce\":\"8\",\"flags\":0,\"tts\":false}"
      );
      assert_eq!(replacement("  "), "\u{2093}");
      assert_eq!(replacement("."), ".");
   }

   #[test]
   fn counts_the_purge() {
      assert_eq!(purge_count(5, 100), 5);
      assert_eq!(purge_count(500, 100), 100);
      assert_eq!(purge_count(-3, 100), 0);
      assert_eq!(purge_count(3, 0), 1);
   }

   #[test]
   fn pages_through_history() {
      assert_eq!(page_path(9, None), "/channels/9/messages?limit=100");
      assert_eq!(
         page_path(9, Some(4)),
         "/channels/9/messages?limit=100&before=4"
      );
      let full: Vec<Entry> = (0..100)
         .map(|n| Entry {
            id: 1000 - n,
            author: if n % 2 == 0 { 1 } else { 2 },
         })
         .collect();
      let mut found = Vec::new();
      assert_eq!(take_mine(&full, 1, 80, &mut found), Some(901));
      assert_eq!(found.len(), 50);
      assert_eq!(take_mine(&full[..10], 1, 80, &mut found), None);
      assert_eq!(found.len(), 55);
      let mut few = Vec::new();
      assert_eq!(take_mine(&full, 1, 3, &mut few), None);
      assert_eq!(few, vec![1000, 998, 996]);
   }

   #[test]
   fn reads_colours() {
      assert_eq!(accent("#ED4245"), "#ed4245");
      assert_eq!(accent("00ff00"), "#00ff00");
      assert_eq!(accent("red"), DEFAULT_ACCENT);
      assert!(trash_svg("bad").contains("fill=\"#ed4245\""));
   }

   #[test]
   fn sums_up() {
      assert_eq!(purge_summary(0, 0), "No messages found to delete.");
      assert_eq!(
         purge_summary(3, 0),
         "Successfully silently deleted 3 message(s)."
      );
      assert_eq!(
         purge_summary(3, 1),
         "Silently deleted 3 message(s); 1 could not be deleted."
      );
      assert_eq!(backoff_ms(Some(7.0)), 7000);
      assert_eq!(backoff_ms(None), 1000);
   }
}
