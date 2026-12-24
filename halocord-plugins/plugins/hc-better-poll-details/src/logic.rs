//! The pure parts of Better Poll Details: keeping vote counts and writing the results line.

/// One answer of a poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
   pub id:    u64,
   pub text:  String,
   pub count: u64,
   pub mine:  bool,
}

/// A poll as the plugin keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Poll {
   pub answers:   Vec<Answer>,
   pub finalized: bool,
}

/// What the results line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is its own setting")]
pub struct Shown {
   pub percent: bool,
   pub count:   bool,
   pub bars:    bool,
   /// The width of a bar in blocks.
   pub width:   usize,
   /// Keep showing after you voted or the poll ended, when Discord shows its own numbers.
   pub always:  bool,
}

impl Poll {
   /// Whether you have voted on it.
   #[must_use]
   pub fn voted(&self) -> bool {
      self.answers.iter().any(|answer| answer.mine)
   }

   /// The total votes cast.
   #[must_use]
   pub fn total(&self) -> u64 {
      self.answers.iter().map(|answer| answer.count).sum()
   }

   /// Counts a vote for `answer` added or, when `add` is false, taken back. `mine` marks your own.
   pub fn vote(&mut self, answer: u64, add: bool, mine: bool) {
      if let Some(found) = self.answers.iter_mut().find(|found| found.id == answer) {
         found.count = if add { found.count + 1 } else { found.count.saturating_sub(1) };
         if mine {
            found.mine = add;
         }
      }
   }
}

/// `count` out of `total` as a whole percentage, rounded like Discord does.
#[must_use]
pub fn percent(count: u64, total: u64) -> u64 {
   (count * 100 + total / 2).checked_div(total).unwrap_or(0)
}

/// A bar of `width` blocks, filled for `share` percent.
#[must_use]
pub fn bar(share: u64, width: usize) -> String {
   let filled = usize::try_from(share.min(100)).unwrap_or(0) * width / 100;
   format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

/// Markdown special characters escaped so an answer prints as written.
#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '<' | '[' | ']') {
         out.push('\\');
      }
      out.push(ch);
   }
   out
}

/// The results lines for `poll`, or none when there is nothing to add to Discord's own view.
#[must_use]
pub fn lines(poll: &Poll, shown: Shown) -> Option<String> {
   if poll.answers.is_empty() || (!shown.percent && !shown.count && !shown.bars) {
      return None;
   }
   if !shown.always && (poll.voted() || poll.finalized) {
      return None;
   }
   let total = poll.total();
   let mut out = Vec::with_capacity(poll.answers.len());
   for answer in &poll.answers {
      let share = percent(answer.count, total);
      let mut parts = vec![format!("**{}**", escape(&answer.text))];
      if shown.bars {
         parts.push(bar(share, shown.width));
      }
      if shown.count {
         parts.push(format!("{} vote{}", answer.count, if answer.count == 1 { "" } else { "s" }));
      }
      if shown.percent {
         parts.push(format!("{share}%"));
      }
      out.push(parts.join("  "));
   }
   Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn poll() -> Poll {
      Poll {
         answers:   vec![
            Answer { id: 1, text: "Yes".to_owned(), count: 3, mine: false },
            Answer { id: 2, text: "No_way".to_owned(), count: 1, mine: false },
         ],
         finalized: false,
      }
   }

   const ALL: Shown = Shown { percent: true, count: true, bars: false, width: 10, always: false };

   #[test]
   fn writes_results() {
      assert_eq!(lines(&poll(), ALL).unwrap(), "**Yes**  3 votes  75%\n**No\\_way**  1 vote  25%");
      let bars = Shown { bars: true, count: false, ..ALL };
      assert_eq!(lines(&poll(), bars).unwrap().lines().next().unwrap(), "**Yes**  ███████░░░  75%");
      let none = Shown { percent: false, count: false, bars: false, ..ALL };
      assert_eq!(lines(&poll(), none), None);
   }

   #[test]
   fn steps_aside_once_discord_shows_its_own() {
      let mut voted = poll();
      voted.vote(2, true, true);
      assert_eq!(lines(&voted, ALL), None);
      assert!(lines(&voted, Shown { always: true, ..ALL }).is_some());
      let ended = Poll { finalized: true, ..poll() };
      assert_eq!(lines(&ended, ALL), None);
   }

   #[test]
   fn counts_votes() {
      let mut poll = poll();
      poll.vote(1, true, false);
      poll.vote(2, false, false);
      poll.vote(2, false, false);
      poll.vote(9, true, false);
      assert_eq!(poll.answers[0].count, 4);
      assert_eq!(poll.answers[1].count, 0);
      poll.vote(1, true, true);
      assert!(poll.voted());
      poll.vote(1, false, true);
      assert!(!poll.voted());
   }

   #[test]
   fn rounds_like_discord() {
      assert_eq!(percent(1, 3), 33);
      assert_eq!(percent(2, 3), 67);
      assert_eq!(percent(0, 0), 0);
      assert_eq!(bar(50, 4), "██░░");
      assert_eq!(bar(100, 3), "███");
   }
}
