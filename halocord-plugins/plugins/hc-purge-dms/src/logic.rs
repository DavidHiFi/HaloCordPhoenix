//! The parts of Purge DMs that need no host: paths, picking messages, answers, the feed and the
//! words on the dialog.

use std::collections::VecDeque;

/// The most messages one page of history holds.
pub const PAGE: usize = 100;

/// Message types Discord lets you delete: a plain message and a reply.
pub const DELETABLE_TYPES: [u64; 2] = [0, 19];

/// Discord's channel type for a one to one DM.
pub const DM: u64 = 1;

/// The page path for history before `before`, newest first.
#[must_use]
pub fn page_path(channel: u64, before: Option<u64>) -> String {
   match before {
      Some(before) => format!("/channels/{channel}/messages?limit={PAGE}&before={before}"),
      None => format!("/channels/{channel}/messages?limit={PAGE}"),
   }
}

/// The path that deletes one message.
#[must_use]
pub fn message_path(channel: u64, id: u64) -> String {
   format!("/channels/{channel}/messages/{id}")
}

/// The body that opens (or finds) the DM with `user`.
#[must_use]
pub fn open_dm_body(user: u64) -> String {
   format!("{{\"recipient_id\":\"{user}\"}}")
}

/// One open private channel: its id, its type and who is in it besides you.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Channel {
   pub id:         u64,
   pub kind:       u64,
   pub recipients: Vec<u64>,
}

/// The one to one DM with `user`, if it is open.
#[must_use]
pub fn find_dm(channels: &[Channel], user: u64) -> Option<u64> {
   channels
      .iter()
      .find(|channel| channel.kind == DM && channel.recipients.as_slice() == [user])
      .map(|channel| channel.id)
}

/// One message in a page of history.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Message {
   pub id:          u64,
   pub kind:        u64,
   pub author:      u64,
   pub content:     String,
   pub attachments: usize,
}

/// Whether the purge deletes `message`: one of yours of a type Discord lets you delete.
#[must_use]
pub fn deletable(message: &Message, me: u64) -> bool {
   message.author == me && DELETABLE_TYPES.contains(&message.kind)
}

/// Where the next page starts, or `None` when this page was the last.
#[must_use]
pub fn next_before(page: &[Message]) -> Option<u64> {
   if page.len() < PAGE {
      return None;
   }
   page.last().map(|message| message.id)
}

/// What Discord's answer to a request means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
   Done,
   /// The message was already deleted.
   Gone,
   /// Wait this many ms and send it again.
   Wait(u32),
   Failed(u16),
}

/// Reads a status code and the `retry_after` seconds a 429 carries.
#[must_use]
pub fn answer(status: u16, retry_after: Option<f64>) -> Answer {
   match status {
      200..300 => Answer::Done,
      404 => Answer::Gone,
      429 => Answer::Wait(backoff_ms(retry_after)),
      other => Answer::Failed(other),
   }
}

/// How long to wait after Discord says "slow down": its own wait plus 100 ms, as the original does.
#[must_use]
pub fn backoff_ms(retry_after_seconds: Option<f64>) -> u32 {
   let wanted = retry_after_seconds.map_or(1000.0, |seconds| seconds * 1000.0 + 100.0);
   let wanted = if wanted.is_nan() { 1000.0 } else { wanted };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let ms = wanted.clamp(250.0, 60_000.0).ceil() as u32;
   ms
}

/// How one delete went.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kill {
   Deleted,
   Gone,
   Failed,
}

/// One line of the feed: the tag, then the message's text on one line, or what it held.
#[must_use]
pub fn feed_line(kill: Kill, message: &Message, width: usize) -> String {
   let tag = match kill {
      Kill::Deleted => "DEL",
      Kill::Gone => "GONE",
      Kill::Failed => "FAIL",
   };
   let text = message.content.split_whitespace().collect::<Vec<_>>().join(" ");
   let text = if !text.is_empty() {
      clip(&text, width)
   } else if message.attachments > 0 {
      format!("[{} attachment(s)]", message.attachments)
   } else {
      "[embed / empty]".to_owned()
   };
   format!("{tag}  {text}")
}

/// `text` cut to `width` characters, with an ellipsis when cut.
#[must_use]
pub fn clip(text: &str, width: usize) -> String {
   let width = width.max(1);
   if text.chars().count() <= width {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(width - 1).collect();
   out.push('\u{2026}');
   out
}

/// The newest lines, newest first, never more than `cap`.
#[derive(Default, Debug)]
pub struct Feed {
   lines: VecDeque<String>,
}

impl Feed {
   /// Adds `line` at the top. Returns true when the oldest line fell off.
   pub fn push(&mut self, line: String, cap: usize) -> bool {
      self.lines.push_front(line);
      let mut dropped = false;
      while self.lines.len() > cap.max(1) {
         self.lines.pop_back();
         dropped = true;
      }
      dropped
   }

   #[must_use]
   pub fn lines(&self) -> &VecDeque<String> {
      &self.lines
   }
}

/// Where a purge is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
   Finding,
   Running,
   Stopping,
   Done,
   Stopped,
   Error(String),
}

impl Status {
   #[must_use]
   pub fn finished(&self) -> bool {
      matches!(self, Self::Done | Self::Stopped | Self::Error(_))
   }

   #[must_use]
   pub fn words(&self) -> String {
      match self {
         Self::Finding => "Finding your DM".to_owned(),
         Self::Running => "Running".to_owned(),
         Self::Stopping => "Stopping after this message".to_owned(),
         Self::Done => "Done".to_owned(),
         Self::Stopped => "Stopped".to_owned(),
         Self::Error(why) => format!("Stopped on an error: {why}"),
      }
   }
}

/// The counts line on the dialog.
#[must_use]
pub fn stats(deleted: usize, scanned: usize, failed: usize) -> String {
   if failed == 0 {
      format!("Deleted {deleted}   Scanned {scanned}")
   } else {
      format!("Deleted {deleted}   Scanned {scanned}   Failed {failed}")
   }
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

   fn message(id: u64, kind: u64, author: u64, content: &str, attachments: usize) -> Message {
      Message { id, kind, author, content: content.to_owned(), attachments }
   }

   #[test]
   fn builds_paths() {
      assert_eq!(page_path(9, None), "/channels/9/messages?limit=100");
      assert_eq!(page_path(9, Some(4)), "/channels/9/messages?limit=100&before=4");
      assert_eq!(message_path(9, 4), "/channels/9/messages/4");
      assert_eq!(open_dm_body(77), "{\"recipient_id\":\"77\"}");
   }

   #[test]
   fn finds_the_dm() {
      let channels = vec![
         Channel { id: 1, kind: 3, recipients: vec![5, 6] },
         Channel { id: 2, kind: DM, recipients: vec![6] },
         Channel { id: 3, kind: DM, recipients: vec![5] },
      ];
      assert_eq!(find_dm(&channels, 5), Some(3));
      assert_eq!(find_dm(&channels, 6), Some(2));
      assert_eq!(find_dm(&channels, 7), None);
   }

   #[test]
   fn picks_only_your_deletable_messages() {
      assert!(deletable(&message(1, 0, 10, "hi", 0), 10));
      assert!(deletable(&message(1, 19, 10, "reply", 0), 10));
      assert!(!deletable(&message(1, 3, 10, "call", 0), 10));
      assert!(!deletable(&message(1, 0, 11, "theirs", 0), 10));
   }

   #[test]
   fn pages_until_a_short_page() {
      let full: Vec<Message> = (0..100).map(|n| message(1000 - n, 0, 1, "", 0)).collect();
      assert_eq!(next_before(&full), Some(901));
      assert_eq!(next_before(&full[..40]), None);
      assert_eq!(next_before(&[]), None);
   }

   #[test]
   fn reads_answers() {
      assert_eq!(answer(204, None), Answer::Done);
      assert_eq!(answer(404, None), Answer::Gone);
      assert_eq!(answer(429, Some(7.0)), Answer::Wait(7100));
      assert_eq!(answer(429, None), Answer::Wait(1000));
      assert_eq!(answer(429, Some(0.01)), Answer::Wait(250));
      assert_eq!(answer(429, Some(f64::NAN)), Answer::Wait(1000));
      assert_eq!(answer(403, None), Answer::Failed(403));
   }

   #[test]
   fn writes_feed_lines() {
      assert_eq!(feed_line(Kill::Deleted, &message(1, 0, 1, "a\nb  c", 0), 80), "DEL  a b c");
      assert_eq!(feed_line(Kill::Failed, &message(1, 0, 1, " ", 2), 80), "FAIL  [2 attachment(s)]");
      assert_eq!(feed_line(Kill::Gone, &message(1, 0, 1, "", 0), 80), "GONE  [embed / empty]");
      assert_eq!(feed_line(Kill::Deleted, &message(1, 0, 1, "abcdef", 0), 4), "DEL  abc\u{2026}");
      assert_eq!(clip("\u{e9}\u{e9}\u{e9}", 2), "\u{e9}\u{2026}");
   }

   #[test]
   fn caps_the_feed() {
      let mut feed = Feed::default();
      assert!(!feed.push("1".to_owned(), 2));
      assert!(!feed.push("2".to_owned(), 2));
      assert!(feed.push("3".to_owned(), 2));
      assert_eq!(feed.lines().iter().collect::<Vec<_>>(), ["3", "2"]);
      assert!(feed.push("4".to_owned(), 0));
      assert_eq!(feed.lines().len(), 1);
   }

   #[test]
   fn words_and_counts() {
      assert_eq!(stats(3, 120, 0), "Deleted 3   Scanned 120");
      assert_eq!(stats(3, 120, 1), "Deleted 3   Scanned 120   Failed 1");
      assert!(Status::Error("x".to_owned()).finished());
      assert!(!Status::Stopping.finished());
      assert_eq!(Status::Error("403".to_owned()).words(), "Stopped on an error: 403");
      assert_eq!(whole(199.6, 50, 10_000), 200);
      assert_eq!(whole(f64::NAN, 50, 10_000), 50);
      assert_eq!(whole(1.0, 50, 10_000), 50);
   }
}
