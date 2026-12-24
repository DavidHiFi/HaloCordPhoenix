//! Picks which messages to delete, keeps the count, and words what the user reads.

/// Discord's first second, in Unix milliseconds.
const EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;

/// Discord never sends more than this many messages in one page to this plugin, so asking for
/// more would make a full page look like the last one.
const PAGE_MAX: u64 = 50;

/// People joining and leaving a group, calls, a group's new name or picture, and raid alerts.
/// Everything else is a message somebody sent, replies included.
const SYSTEM_KINDS: [u64; 9] = [1, 2, 3, 4, 5, 36, 37, 38, 39];

/// Discovery notices and a thread's copy of its first message, which Discord lets nobody delete.
const FIXED_KINDS: [u64; 5] = [14, 15, 16, 17, 21];

/// One message from a channel page, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
   pub id:     u64,
   pub author: u64,
   pub kind:   u64,
}

/// What a run does with one message.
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
   pub only_mine:   bool,
   pub skip_system: bool,
   /// Oldest message time to touch, in Unix milliseconds. 0 means no limit.
   pub cutoff_ms:   u64,
}

impl Rules {
   #[must_use]
   pub fn verdict(&self, message: Seen) -> Verdict {
      if self.cutoff_ms != 0 && sent_ms(message.id) < self.cutoff_ms {
         return Verdict::Stop;
      }
      let system = self.skip_system && SYSTEM_KINDS.contains(&message.kind);
      let fixed = FIXED_KINDS.contains(&message.kind);
      if system || fixed || (self.only_mine && message.author != self.me) {
         return Verdict::Skip;
      }
      Verdict::Delete
   }
}

/// The oldest time to touch for an age limit in days, 0 for no limit.
#[must_use]
pub const fn cutoff_ms(max_age_days: u64, now_ms: u64) -> u64 {
   if max_age_days == 0 {
      0
   } else {
      now_ms.saturating_sub(max_age_days.saturating_mul(DAY_MS))
   }
}

/// When a message was sent, from its id.
#[must_use]
pub const fn sent_ms(id: u64) -> u64 {
   (id >> 22) + EPOCH_MS
}

/// How many messages to ask for at once.
#[must_use]
pub const fn page_size(batch: u64) -> u64 {
   if batch == 0 {
      1
   } else if batch > PAGE_MAX {
      PAGE_MAX
   } else {
      batch
   }
}

/// How long Discord asks us to wait, or `fallback` when its answer does not say.
#[must_use]
pub fn retry_after_ms(seconds: Option<f64>, fallback: u64) -> u64 {
   match seconds {
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "clamped to an hour first"
      )]
      Some(seconds) if seconds > 0.0 => (seconds.min(3600.0) * 1000.0).ceil() as u64,
      _ => fallback,
   }
}

/// The count for one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
   /// About how many messages the count found to delete.
   pub total:      u64,
   pub deleted:    u64,
   pub failed:     u64,
   pub skipped:    u64,
   pub started_ms: u64,
}

impl Stats {
   /// Deletes tried so far. The total only counts messages to delete, so the ones left alone
   /// stay out of the percentage.
   #[must_use]
   pub const fn tried(&self) -> u64 {
      self.deleted + self.failed
   }

   /// The estimate only looks at the newest pages, so a long channel passes it.
   #[must_use]
   pub fn shown_total(&self) -> u64 {
      self.total.max(self.tried())
   }

   #[must_use]
   pub fn percent(&self) -> u64 {
      percent(self.tried(), self.shown_total())
   }

   #[must_use]
   pub fn status_row(&self) -> String {
      format!(
         "Cleaning in progress: {}% ({}/{})",
         self.percent(),
         self.tried(),
         self.shown_total()
      )
   }

   /// The title and text of the progress notification.
   #[must_use]
   pub fn progress(&self, now_ms: u64) -> (String, String) {
      let elapsed = now_ms.saturating_sub(self.started_ms);
      let left = self.shown_total() - self.tried();
      let wait = if self.tried() == 0 || left == 0 {
         String::new()
      } else {
         format!(", about {} left", span(elapsed.saturating_mul(left) / self.tried()))
      };
      (
         format!("Cleaning in progress ({}%)", self.percent()),
         format!(
            "{}/{} done. {} deleted, {} failed, {} skipped.\n{} so far{wait}",
            self.tried(),
            self.shown_total(),
            self.deleted,
            self.failed,
            self.skipped,
            span(elapsed)
         ),
      )
   }

   /// The title and text once a run is over.
   #[must_use]
   pub fn finished(&self, end: End, now_ms: u64) -> (String, String) {
      let title = match end {
         End::Done => "Cleaning completed",
         End::Stopped => "Cleaning stopped",
         End::Unreadable => "Cleaning stopped early",
      };
      let mut text = if self.failed > 0 {
         format!(
            "{} deleted, {} failed, {} skipped",
            self.deleted, self.failed, self.skipped
         )
      } else {
         format!("{} deleted", plural(self.deleted, "message"))
      };
      if end == End::Unreadable {
         text.push_str(". Discord stopped sending this channel's older messages");
      }
      let elapsed = now_ms.saturating_sub(self.started_ms);
      if elapsed > 10_000 {
         text.push_str(&format!(
            "\n{} ({}% success)",
            span(elapsed),
            percent(self.deleted, self.tried())
         ));
      }
      (title.to_owned(), text)
   }
}

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
   Done,
   Stopped,
   Unreadable,
}

fn percent(part: u64, whole: u64) -> u64 {
   (part * 100 + whole / 2).checked_div(whole).unwrap_or(0)
}

/// `42s` under a minute, `3min 5s` after.
#[must_use]
pub fn span(ms: u64) -> String {
   let secs = (ms + 500) / 1000;
   if secs < 60 {
      format!("{secs}s")
   } else {
      format!("{}min {}s", secs / 60, secs % 60)
   }
}

#[must_use]
pub fn plural(count: u64, word: &str) -> String {
   if count == 1 {
      format!("1 {word}")
   } else {
      format!("{count} {word}s")
   }
}

/// The question before a run. `capped` is set when the count stopped before the channel did.
#[must_use]
pub fn question(channel: &str, count: u64, capped: bool, only_mine: bool) -> String {
   let whose = if only_mine { "of your " } else { "" };
   let how_many = match (count, capped) {
      (0, _) => format!("any {whose}messages it finds"),
      (_, true) => format!("{count} or more {whose}messages"),
      (1, false) if only_mine => "1 of your messages".to_owned(),
      (_, false) => format!("about {count} {whose}messages"),
   };
   let others = if only_mine {
      ""
   } else {
      " That includes other people's messages."
   };
   format!("This deletes {how_many} in {channel}.{others} It can't be undone.")
}

#[cfg(test)]
mod tests {
   use super::*;

   const MINE: Rules = Rules {
      me:          7,
      only_mine:   true,
      skip_system: true,
      cutoff_ms:   0,
   };

   fn seen(author: u64, kind: u64) -> Seen {
      Seen {
         id: 5 << 22,
         author,
         kind,
      }
   }

   #[test]
   fn picks_own_messages() {
      assert_eq!(MINE.verdict(seen(7, 0)), Verdict::Delete);
      assert_eq!(MINE.verdict(seen(8, 0)), Verdict::Skip);
      let all = Rules {
         only_mine: false,
         ..MINE
      };
      assert_eq!(all.verdict(seen(8, 0)), Verdict::Delete);
   }

   #[test]
   fn replies_and_command_answers_are_not_system_messages() {
      for kind in [0, 6, 7, 19, 20] {
         assert_eq!(MINE.verdict(seen(7, kind)), Verdict::Delete, "{kind}");
      }
      for kind in SYSTEM_KINDS {
         assert_eq!(MINE.verdict(seen(7, kind)), Verdict::Skip, "{kind}");
      }
      let loose = Rules {
         skip_system: false,
         ..MINE
      };
      assert_eq!(loose.verdict(seen(7, 3)), Verdict::Delete);
      assert_eq!(loose.verdict(seen(7, 21)), Verdict::Skip);
   }

   #[test]
   fn stops_at_the_age_limit() {
      let now = EPOCH_MS + 10 * DAY_MS;
      let rules = Rules {
         cutoff_ms: cutoff_ms(2, now),
         ..MINE
      };
      let aged = |days: u64| Seen {
         id: (now - days * DAY_MS - EPOCH_MS) << 22,
         ..seen(7, 0)
      };
      assert_eq!(rules.verdict(aged(1)), Verdict::Delete);
      assert_eq!(rules.verdict(aged(3)), Verdict::Stop);
      assert_eq!(cutoff_ms(0, now), 0);
   }

   #[test]
   fn pages_stay_within_what_discord_sends() {
      assert_eq!(page_size(0), 1);
      assert_eq!(page_size(25), 25);
      assert_eq!(page_size(100), 50);
   }

   #[test]
   fn waits_as_long_as_discord_asks() {
      assert_eq!(retry_after_ms(Some(1.25), 1000), 1250);
      assert_eq!(retry_after_ms(Some(0.0), 700), 700);
      assert_eq!(retry_after_ms(None, 700), 700);
      assert_eq!(retry_after_ms(Some(f64::INFINITY), 1), 3_600_000);
   }

   #[test]
   fn progress_reads_right() {
      let stats = Stats {
         total:      40,
         deleted:    9,
         failed:     1,
         skipped:    3,
         started_ms: 1000,
      };
      let (title, text) = stats.progress(21_000);
      assert_eq!(title, "Cleaning in progress (25%)");
      assert_eq!(
         text,
         "10/40 done. 9 deleted, 1 failed, 3 skipped.\n20s so far, about 1min 0s left"
      );
      assert_eq!(stats.status_row(), "Cleaning in progress: 25% (10/40)");
   }

   #[test]
   fn a_low_estimate_never_passes_a_hundred() {
      let stats = Stats {
         total: 2,
         deleted: 5,
         ..Stats::default()
      };
      assert_eq!(stats.percent(), 100);
      assert_eq!(stats.progress(1000).0, "Cleaning in progress (100%)");
      assert_eq!(Stats::default().percent(), 0);
   }

   #[test]
   fn the_last_word() {
      let mut stats = Stats {
         deleted: 1,
         ..Stats::default()
      };
      let done = stats.finished(End::Done, 5000);
      assert_eq!(done, ("Cleaning completed".into(), "1 message deleted".into()));
      stats.deleted = 3;
      stats.failed = 1;
      let (title, text) = stats.finished(End::Stopped, 65_000);
      assert_eq!(title, "Cleaning stopped");
      assert_eq!(text, "3 deleted, 1 failed, 0 skipped\n1min 5s (75% success)");
      assert!(stats.finished(End::Unreadable, 0).1.contains("older messages"));
   }

   #[test]
   fn the_question_says_whose_messages_go() {
      assert_eq!(
         question("#general", 12, false, true),
         "This deletes about 12 of your messages in #general. It can't be undone."
      );
      assert!(question("#general", 1, false, true).contains("1 of your messages"));
      assert!(question("#general", 500, true, true).contains("500 or more"));
      assert!(question("#general", 0, true, true).contains("any of your messages"));
      assert!(question("#general", 3, false, false).contains("other people's"));
   }
}
