//! Picks which of your messages to delete and reads Discord's slow-down answers.

/// Discord's first second, in Unix milliseconds.
const EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;

/// One message from a channel page, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
   pub id:     u64,
   pub author: u64,
   pub kind:   u64,
}

/// What the scan does with one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
   Delete,
   Skip,
   /// Older than the age limit, and every later message is older still.
   Stop,
}

#[derive(Clone, Copy, Debug)]
pub struct Rules {
   pub me:          u64,
   /// Oldest message time to touch, in Unix milliseconds. 0 means no limit.
   pub cutoff_ms:   u64,
   pub skip_system: bool,
}

impl Rules {
   #[must_use]
   pub fn new(me: u64, max_age_days: u64, now_ms: u64, skip_system: bool) -> Self {
      let cutoff_ms = if max_age_days == 0 {
         0
      } else {
         now_ms.saturating_sub(max_age_days.saturating_mul(DAY_MS))
      };
      Self { me, cutoff_ms, skip_system }
   }

   #[must_use]
   pub fn verdict(&self, message: Seen) -> Verdict {
      if self.cutoff_ms != 0 && sent_ms(message.id) < self.cutoff_ms {
         return Verdict::Stop;
      }
      if message.author != self.me {
         return Verdict::Skip;
      }
      if self.skip_system && !is_chat(message.kind) {
         return Verdict::Skip;
      }
      Verdict::Delete
   }
}

/// When a message was sent, from its id.
#[must_use]
pub const fn sent_ms(id: u64) -> u64 {
   (id >> 22) + EPOCH_MS
}

/// Plain messages and replies. Joins, pins, calls and the like are system messages.
#[must_use]
pub const fn is_chat(kind: u64) -> bool {
   matches!(kind, 0 | 19)
}

/// How long Discord asks us to wait, from a 429 body, clamped to a minute.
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

#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   if count == 1 {
      format!("1 {word}")
   } else {
      format!("{count} {word}s")
   }
}

/// The closing line for a run.
#[must_use]
pub fn summary(deleted: usize, failed: usize, stopped: bool, scanned: usize) -> String {
   let mut text = format!("Deleted {}", plural(deleted, "message"));
   if failed > 0 {
      text.push_str(&format!(", {failed} couldn't be deleted"));
   }
   if stopped {
      text.push_str(". Stopped early");
   }
   text.push_str(&format!(" (looked through {scanned})."));
   text
}

#[cfg(test)]
mod tests {
   use super::*;

   fn id_at(ms: u64) -> u64 {
      (ms - EPOCH_MS) << 22
   }

   #[test]
   fn picks_own_chat_messages() {
      let rules = Rules::new(7, 0, 0, true);
      let mine = Seen { id: id_at(EPOCH_MS + 5), author: 7, kind: 0 };
      assert_eq!(rules.verdict(mine), Verdict::Delete);
      assert_eq!(rules.verdict(Seen { kind: 19, ..mine }), Verdict::Delete);
      assert_eq!(rules.verdict(Seen { kind: 6, ..mine }), Verdict::Skip);
      assert_eq!(rules.verdict(Seen { author: 8, ..mine }), Verdict::Skip);
      let loose = Rules::new(7, 0, 0, false);
      assert_eq!(loose.verdict(Seen { kind: 6, ..mine }), Verdict::Delete);
   }

   #[test]
   fn stops_at_age_limit() {
      let now = EPOCH_MS + 10 * DAY_MS;
      let rules = Rules::new(7, 2, now, true);
      let fresh = Seen { id: id_at(now - DAY_MS), author: 7, kind: 0 };
      let old = Seen { id: id_at(now - 3 * DAY_MS), author: 7, kind: 0 };
      assert_eq!(rules.verdict(fresh), Verdict::Delete);
      assert_eq!(rules.verdict(old), Verdict::Stop);
      assert_eq!(sent_ms(fresh.id), now - DAY_MS);
   }

   #[test]
   fn text() {
      assert_eq!(retry_after_ms(r#"{"message":"slow","retry_after": 1.25}"#), 1250);
      assert_eq!(retry_after_ms("{}"), 1000);
      assert_eq!(summary(1, 0, false, 40), "Deleted 1 message (looked through 40).");
      assert_eq!(summary(3, 2, true, 9), "Deleted 3 messages, 2 couldn't be deleted. Stopped early (looked through 9).");
   }
}
