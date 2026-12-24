//! What `/purge` decides, kept free of host calls so it can be tested.

/// Messages per history page, Discord's largest.
pub const PAGE: usize = 100;
/// Pages read at most, so a purge in a busy channel cannot run forever.
pub const MAX_PAGES: usize = 50;
/// The original's pause between deletes.
pub const DEFAULT_DELAY_MS: u32 = 1500;

pub const INVALID: &str = "> Invalid amount specified.";
pub const FAILED: &str = "> Error: Failed to delete messages";

#[must_use]
pub fn deleting(amount: usize) -> String {
   format!("> deleting {amount} messages.")
}

#[must_use]
pub fn deleted(count: usize) -> String {
   format!("> deleted {count} messages")
}

/// The amount asked for, or `None` when it is missing or not above zero.
#[must_use]
pub fn amount(asked: Option<i64>) -> Option<usize> {
   asked.filter(|value| *value > 0).and_then(|value| usize::try_from(value).ok())
}

/// The pause between deletes: the original's 1500 ms unless set, never below zero or past a minute.
#[must_use]
pub fn delay(asked: Option<i64>) -> u32 {
   asked.map_or(DEFAULT_DELAY_MS, |value| u32::try_from(value.clamp(0, 60_000)).unwrap_or(DEFAULT_DELAY_MS))
}

#[must_use]
pub fn page_path(channel: u64, before: Option<u64>) -> String {
   match before {
      Some(before) => format!("/channels/{channel}/messages?limit={PAGE}&before={before}"),
      None => format!("/channels/{channel}/messages?limit={PAGE}"),
   }
}

#[must_use]
pub fn message_path(channel: u64, id: u64) -> String {
   format!("/channels/{channel}/messages/{id}")
}

/// One message from a history page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seen {
   pub id:     u64,
   pub kind:   u64,
   pub author: u64,
}

/// Plain messages, replies and slash command results can be deleted by their sender.
#[must_use]
pub fn deletable(message: &Seen, me: u64) -> bool {
   message.author == me && matches!(message.kind, 0 | 19 | 20)
}

/// Up to `left` of your messages on the page, in page order (newest first).
#[must_use]
pub fn own(page: &[Seen], me: u64, left: usize) -> Vec<u64> {
   page.iter().filter(|message| deletable(message, me)).map(|message| message.id).take(left).collect()
}

/// The id to read before for the next page, or `None` when this page was the last.
#[must_use]
pub fn next_before(page: &[Seen]) -> Option<u64> {
   if page.len() < PAGE {
      return None;
   }
   page.last().map(|message| message.id)
}

/// What Discord's answer to a request means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
   Done,
   /// Not found: the message or channel is gone.
   Gone,
   /// Wait this many ms and send it again.
   Wait(u32),
   Failed(u16),
}

#[must_use]
pub fn answer(status: u16, retry_after: Option<f64>) -> Answer {
   match status {
      200..300 => Answer::Done,
      404 => Answer::Gone,
      429 => Answer::Wait(backoff_ms(retry_after)),
      other => Answer::Failed(other),
   }
}

/// Discord's own wait plus 100 ms, one second when it gave none, kept between 250 ms and a minute.
#[must_use]
pub fn backoff_ms(retry_after_seconds: Option<f64>) -> u32 {
   let wanted = retry_after_seconds.map_or(1000.0, |seconds| seconds * 1000.0 + 100.0);
   let wanted = if wanted.is_nan() { 1000.0 } else { wanted };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let ms = wanted.clamp(250.0, 60_000.0).ceil() as u32;
   ms
}

#[cfg(test)]
mod tests {
   use super::*;

   fn seen(id: u64, author: u64, kind: u64) -> Seen {
      Seen { id, kind, author }
   }

   #[test]
   fn amount_must_be_above_zero() {
      assert_eq!(amount(None), None);
      assert_eq!(amount(Some(0)), None);
      assert_eq!(amount(Some(-3)), None);
      assert_eq!(amount(Some(5)), Some(5));
   }

   #[test]
   fn delay_defaults_to_the_original() {
      assert_eq!(delay(None), 1500);
      assert_eq!(delay(Some(-10)), 0);
      assert_eq!(delay(Some(200)), 200);
      assert_eq!(delay(Some(999_999)), 60_000);
   }

   #[test]
   fn only_your_deletable_messages_up_to_the_amount() {
      let page = [seen(9, 1, 0), seen(8, 2, 0), seen(7, 1, 7), seen(6, 1, 19), seen(5, 1, 0)];
      assert_eq!(own(&page, 1, 10), vec![9, 6, 5]);
      assert_eq!(own(&page, 1, 2), vec![9, 6]);
      assert_eq!(own(&page, 1, 0), Vec::<u64>::new());
   }

   #[test]
   fn next_page_only_after_a_full_one() {
      let short = [seen(3, 1, 0)];
      assert_eq!(next_before(&short), None);
      let full: Vec<Seen> = (0..100).map(|n| seen(1000 - n, 1, 0)).collect();
      assert_eq!(next_before(&full), Some(901));
   }

   #[test]
   fn paths() {
      assert_eq!(page_path(5, None), "/channels/5/messages?limit=100");
      assert_eq!(page_path(5, Some(7)), "/channels/5/messages?limit=100&before=7");
      assert_eq!(message_path(5, 7), "/channels/5/messages/7");
   }

   #[test]
   fn answers_and_waits() {
      assert_eq!(answer(204, None), Answer::Done);
      assert_eq!(answer(404, None), Answer::Gone);
      assert_eq!(answer(403, None), Answer::Failed(403));
      assert_eq!(answer(429, Some(1.5)), Answer::Wait(1600));
      assert_eq!(answer(429, None), Answer::Wait(1000));
      assert_eq!(backoff_ms(Some(0.0)), 250);
      assert_eq!(backoff_ms(Some(f64::NAN)), 1000);
   }

   #[test]
   fn wording_matches_the_original() {
      assert_eq!(deleting(4), "> deleting 4 messages.");
      assert_eq!(deleted(3), "> deleted 3 messages");
   }
}
