//! How Character Counter counts the message box and words its label, with no
//! Sunbird calls, so it tests on the host.

pub const STANDARD: usize = 2000;
pub const NITRO: usize = 4000;

/// A cached account limit, with one request in flight and a cooldown after failure.
#[derive(Default)]
pub struct AccountLimit {
   has_nitro:  bool,
   pending:    bool,
   refresh_at: u64,
}

impl AccountLimit {
   #[must_use]
   pub fn max(&self) -> usize {
      if self.has_nitro { NITRO } else { STANDARD }
   }

   pub fn start_refresh(&mut self, now: u64) -> bool {
      if self.pending || now < self.refresh_at {
         return false;
      }
      self.pending = true;
      true
   }

   /// Records the reply and reports whether the limit changed.
   pub fn finish_refresh(&mut self, now: u64, has_nitro: Option<bool>) -> bool {
      let previous = self.has_nitro;
      self.pending = false;
      self.refresh_at = now.saturating_add(if let Some(has_nitro) = has_nitro {
         self.has_nitro = has_nitro;
         5 * 60 * 1000
      } else {
         30 * 1000
      });
      previous != self.has_nitro
   }
}

/// How full the message is, which picks the counter's look.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
   /// Well under the limit.
   Calm,
   /// Getting close to the limit.
   Near,
   /// At or over the danger mark, or past the limit.
   Full,
}

/// What the label shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
   /// Put the selected count in front, as `12/340/2000`, while text is selected.
   pub selected: bool,
   /// End with the limit, as `340/2000`.
   pub max:      bool,
   /// Count down to the limit, as `1660 left`, in place of counting up.
   pub left:     bool,
}

/// Characters in `text`, measured in UTF-16 code units like the original counter.
#[must_use]
pub fn count(text: &str) -> usize {
   if text.is_ascii() { text.len() } else { text.encode_utf16().count() }
}

/// Cursor and selection changes reuse the last draft's total.
#[derive(Default)]
pub struct DraftCount {
   text: String,
   count: usize,
}

impl DraftCount {
   pub fn measure(&mut self, text: String, selection: Option<(u32, u32)>) -> (usize, usize) {
      if self.text != text {
         self.count = count(&text);
         self.text = text;
      }
      let selected = selection.map_or(0, |(start, end)| self.selected(start, end));
      (self.count, selected)
   }

   fn selected(&self, start: u32, end: u32) -> usize {
      if start == end {
         return 0;
      }
      let (Ok(start), Ok(end)) = (usize::try_from(start), usize::try_from(end)) else {
         return 0;
      };
      let Some(range) = self.text.get(start.min(end)..start.max(end)) else {
         return 0;
      };
      if range.len() == self.text.len() { self.count } else { count(range) }
   }
}

/// The counter's text.
#[must_use]
pub fn label(count: usize, selected: usize, max: usize, shape: Shape) -> String {
   let mut label = String::new();
   if shape.selected && selected > 0 {
      label.push_str(&format!("{selected}/"));
   }
   if shape.left {
      let left = i64::try_from(max).unwrap_or(i64::MAX)
         - i64::try_from(count).unwrap_or(i64::MAX);
      label.push_str(&format!("{left} left"));
   } else {
      label.push_str(&count.to_string());
      if shape.max {
         label.push_str(&format!("/{max}"));
      }
   }
   label
}

/// How full `count` of `max` is, with `near` and `full` as percentages.
#[must_use]
pub fn tier(count: usize, max: usize, near: f64, full: f64) -> Tier {
   if count == 0 {
      return Tier::Calm;
   }
   if count >= max {
      return Tier::Full;
   }
   let near = if near.is_finite() { near.clamp(0.0, 100.0) } else { 75.0 };
   let full = if full.is_finite() { full.clamp(0.0, 100.0) } else { 90.0 };
   #[allow(clippy::cast_precision_loss, reason = "message lengths are far below 2^52")]
   let percent = count as f64 * 100.0 / max as f64;
   if percent >= full {
      Tier::Full
   } else if percent >= near {
      Tier::Near
   } else {
      Tier::Calm
   }
}

/// Words in `text`, split on white space.
#[must_use]
pub fn words(text: &str) -> usize {
   text.split_whitespace().count()
}

#[cfg(test)]
mod tests {
   use super::*;

   const FULL: Shape = Shape {
      selected: true,
      max:      true,
      left:     false,
   };

   #[test]
   fn counts_as_javascript_string_length() {
      assert_eq!(count("héllo 👋"), 8);
      assert_eq!(count("e\u{301}"), 2);
      assert_eq!(count("👩‍👩‍👧‍👦\n你好"), 14);
      assert_eq!(count("one\r\ntwo"), 8);
      assert_eq!(count(""), 0);
   }

   #[test]
   fn selection_counts_the_chosen_range() {
      let mut draft = DraftCount::default();
      for (selection, selected) in [
         ((1, 5), 2),
         ((5, 1), 2),
         ((5, 5), 0),
         ((2, 5), 0),
         ((1, 99), 0),
         ((0, 8), 5),
      ] {
         assert_eq!(draft.measure("a👋éb".into(), Some(selection)), (5, selected));
      }
      assert_eq!(draft.measure("a👋éb".into(), None), (5, 0));
   }

   #[test]
   fn replacing_a_selection_recounts_a_draft_of_the_same_byte_length() {
      let mut draft = DraftCount::default();
      assert_eq!(draft.measure("a👋b".into(), Some((1, 5))), (4, 2));
      assert_eq!(draft.measure("aééb".into(), Some((5, 5))), (4, 0));
      assert_eq!(draft.measure("abcdef".into(), Some((1, 5))), (6, 4));
      assert_eq!(draft.measure("acdeb".into(), Some((1, 4))), (5, 3));
      assert_eq!(draft.measure(String::new(), Some((0, 0))), (0, 0));
   }

   #[test]
   fn label_has_the_parts_asked_for() {
      assert_eq!(label(340, 0, 2000, FULL), "340/2000");
      assert_eq!(label(340, 12, 2000, FULL), "12/340/2000");
      assert_eq!(
         label(340, 12, 2000, Shape {
            selected: false,
            ..FULL
         }),
         "340/2000"
      );
      assert_eq!(
         label(340, 0, 2000, Shape {
            max: false,
            ..FULL
         }),
         "340"
      );
      assert_eq!(
         label(2010, 0, 2000, Shape {
            left: true,
            ..FULL
         }),
         "-10 left"
      );
   }

   #[test]
   fn emoji_draft_and_selection_use_the_same_units_as_the_limit() {
      let draft = "👋".repeat(1001);
      let (used, selected) = DraftCount::default().measure(draft, Some((0, 4)));

      assert_eq!(label(used, selected, 2000, FULL), "2/2002/2000");
      assert_eq!(tier(used, 2000, 75.0, 90.0), Tier::Full);
   }

   #[test]
   fn account_limit_deduplicates_requests_and_keeps_the_last_good_limit() {
      let mut account = AccountLimit::default();
      assert_eq!(account.max(), STANDARD);
      assert!(account.start_refresh(0));
      assert!(!account.start_refresh(1));
      assert!(account.finish_refresh(1, Some(true)));
      assert_eq!(account.max(), NITRO);
      assert_eq!(AccountLimit::default().max(), STANDARD);
      assert!(!account.start_refresh(300_000));
      assert!(account.start_refresh(300_001));
      assert!(!account.finish_refresh(300_002, None));
      assert_eq!(account.max(), NITRO);
      assert!(!account.start_refresh(330_001));
      assert!(account.start_refresh(330_002));
      assert!(account.finish_refresh(330_003, Some(false)));
      assert_eq!(account.max(), STANDARD);
      assert!(account.start_refresh(630_003));
      assert!(!account.finish_refresh(630_004, Some(false)));
   }

   #[test]
   fn tiers_follow_the_marks() {
      assert_eq!(tier(100, 2000, 75.0, 90.0), Tier::Calm);
      assert_eq!(tier(1500, 2000, 75.0, 90.0), Tier::Near);
      assert_eq!(tier(1800, 2000, 75.0, 90.0), Tier::Full);
      assert_eq!(tier(2000, 2000, 101.0, 101.0), Tier::Full);
      assert_eq!(tier(2001, 2000, 101.0, 101.0), Tier::Full);
      assert_eq!(tier(0, 0, 75.0, 90.0), Tier::Calm);
      assert_eq!(tier(0, 2000, 0.0, 0.0), Tier::Calm);
      assert_eq!(tier(1999, 2000, 75.0, 101.0), Tier::Near);
      assert_eq!(tier(1600, 2000, 90.0, 75.0), Tier::Full);
      assert_eq!(tier(1600, 2000, f64::NAN, f64::INFINITY), Tier::Near);
   }

   #[test]
   fn words_split_on_spaces() {
      assert_eq!(words("  one two\nthree "), 3);
      assert_eq!(words(""), 0);
   }
}
