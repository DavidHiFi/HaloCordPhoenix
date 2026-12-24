//! Which messages a cleanup deletes, and the search addresses. Kept free of the
//! SDK so it tests on the host.

/// One message from a search page, as the filters need it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
   pub id:        u64,
   pub author:    u64,
   pub bot:       bool,
   pub channel:   u64,
   pub content:   String,
   pub at_ms:     Option<u64>,
   pub has_media: bool,
}

/// User IDs from a settings list, split by commas or spaces.
#[must_use]
pub fn parse_ids(list: &str) -> Vec<u64> {
   list.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|part| part.trim().parse().ok()).collect()
}

/// A setting held between `low` and `high`, rounded down.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
pub const fn held(value: f64, low: f64, high: f64) -> u64 {
   let value = if value.is_nan() { low } else { value };
   let value = if value < low { low } else if value > high { high } else { value };
   value as u64
}

/// Older than `days` days at `now_ms`. Messages with no time are never old.
#[must_use]
pub fn is_old(seen: &Seen, days: u64, now_ms: u64) -> bool {
   let Some(at) = seen.at_ms else { return false };
   now_ms.saturating_sub(at) > days.saturating_mul(86_400_000)
}

/// Whether the author is on a never-delete list.
#[must_use]
pub fn protected(seen: &Seen, ids: &[u64]) -> bool {
   ids.contains(&seen.author)
}

/// Whether this is a bot the settings say to leave alone.
#[must_use]
pub fn ignored_bot(seen: &Seen, ids: &[u64]) -> bool {
   seen.bot && ids.contains(&seen.author)
}

/// Short enough to count as spam: some text, at most `most` characters.
#[must_use]
pub fn short_spam(seen: &Seen, most: u64) -> bool {
   let text = seen.content.trim();
   !text.is_empty() && (text.chars().count() as u64) <= most
}

/// Between two message IDs, those two included, either way round.
#[must_use]
pub const fn between(seen: &Seen, from: u64, to: u64) -> bool {
   let (low, high) = if from <= to { (from, to) } else { (to, from) };
   seen.id >= low && seen.id <= high
}

/// Whether a progress note is due at `count` deleted.
#[must_use]
pub const fn progress_due(count: u64, step: u64) -> bool {
   step > 0 && count > 0 && count.is_multiple_of(step)
}

/// The search address for one page. Guild search covers a whole server, channel
/// search one channel; both take the same filters the original used.
#[must_use]
pub fn search_path(channel: u64, guild: Option<u64>, author: Option<u64>, offset: u64) -> String {
   let base = match guild {
      Some(guild) => format!("/guilds/{guild}/messages/search"),
      None => format!("/channels/{channel}/messages/search"),
   };
   let author = author.map_or_else(String::new, |author| format!("&author_id={author}"));
   format!("{base}?include_nsfw=true&offset={offset}&channel_id={channel}{author}")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn seen(id: u64) -> Seen {
      Seen { id, author: 7, channel: 1, ..Default::default() }
   }

   #[test]
   fn filters_work() {
      let mut msg = seen(10);
      msg.content = "ok".to_owned();
      msg.at_ms = Some(0);
      assert!(short_spam(&msg, 3));
      assert!(!short_spam(&msg, 1));
      assert!(is_old(&msg, 7, 8 * 86_400_000));
      assert!(!is_old(&msg, 7, 6 * 86_400_000));
      assert!(protected(&msg, &[7]));
      assert!(!ignored_bot(&msg, &[7]));
      msg.bot = true;
      assert!(ignored_bot(&msg, &[7]));
   }

   #[test]
   fn between_either_way() {
      assert!(between(&seen(15), 10, 20));
      assert!(between(&seen(10), 20, 10));
      assert!(between(&seen(20), 10, 20));
      assert!(!between(&seen(9), 10, 20));
   }

   #[test]
   fn clamps_and_progress() {
      assert_eq!(held(800.0, 0.0, 60_000.0), 800);
      assert_eq!(held(-5.0, 0.0, 60_000.0), 0);
      assert_eq!(held(f64::NAN, 3.0, 9.0), 3);
      assert!(progress_due(100, 50));
      assert!(!progress_due(99, 50));
      assert!(!progress_due(100, 0));
      assert_eq!(parse_ids("1, 2 3"), vec![1, 2, 3]);
   }

   #[test]
   fn search_addresses() {
      assert_eq!(
         search_path(5, None, None, 0),
         "/channels/5/messages/search?include_nsfw=true&offset=0&channel_id=5"
      );
      assert!(search_path(5, Some(9), Some(7), 25).starts_with("/guilds/9/messages/search?"));
      assert!(search_path(5, Some(9), Some(7), 25).contains("&author_id=7"));
   }
}
