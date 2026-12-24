//! Message Reminders' list, times and saved form. Std only, so it tests on the host.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
   pub message:   u64,
   pub channel:   u64,
   /// `None` in DMs.
   pub guild:     Option<u64>,
   pub author:    String,
   pub content:   String,
   /// Milliseconds since 1970.
   pub remind_at: u64,
}

impl Reminder {
   fn key(&self) -> (u64, u64) {
      (self.remind_at, self.message)
   }
}

#[derive(Default)]
pub struct Reminders {
   list:          Vec<Reminder>,
   last_delivery: Option<u64>,
}

// Sunbird shows three banners for five seconds and drops the oldest when its queue fills.
const BATCH_SIZE: usize = 3;
const BATCH_GAP_MS: u64 = 5_000;

impl Reminders {
   #[must_use]
   pub fn new(mut list: Vec<Reminder>) -> Self {
      list.sort_by_key(Reminder::key);
      list.dedup_by_key(|reminder| reminder.key());
      Self { list, last_delivery: None }
   }

   #[must_use]
   pub fn list(&self) -> &[Reminder] {
      &self.list
   }

   #[must_use]
   pub fn next(&self) -> Option<u64> {
      let at = self.list.first()?.remind_at;
      Some(self.last_delivery.map_or(at, |last| at.max(last.saturating_add(BATCH_GAP_MS))))
   }

   pub fn add(&mut self, reminder: Reminder, save: impl FnOnce(&[Reminder]) -> bool) -> bool {
      let Err(index) = self.list.binary_search_by_key(&reminder.key(), Reminder::key) else {
         return true;
      };
      self.list.insert(index, reminder);
      if save(&self.list) {
         return true;
      }
      self.list.remove(index);
      false
   }

   pub fn cancel(&mut self, reminder: &Reminder, save: impl FnOnce(&[Reminder]) -> bool) -> bool {
      let Ok(index) = self.list.binary_search_by_key(&reminder.key(), Reminder::key) else {
         return true;
      };
      let removed = self.list.remove(index);
      if save(&self.list) {
         return true;
      }
      self.list.insert(index, removed);
      false
   }

   pub fn take_due(
      &mut self,
      now: u64,
      save: impl FnOnce(&[Reminder]) -> bool,
   ) -> Option<Vec<Reminder>> {
      if self.last_delivery.is_some_and(|last| last > now) {
         self.last_delivery = None;
      }
      if self.next().is_none_or(|next| next > now) {
         return Some(Vec::new());
      }
      let due = self.list.partition_point(|reminder| reminder.remind_at <= now).min(BATCH_SIZE);
      if !save(&self.list[due..]) {
         return None;
      }
      self.last_delivery = Some(now);
      Some(self.list.drain(..due).collect())
   }
}

/// Recheck the wall clock after a system clock change and retry failed writes.
pub const CHECK_MS: u32 = 30_000;

#[derive(Default)]
pub struct Wake {
   at:         Option<u64>,
   generation: u64,
}

impl Wake {
   pub fn plan(&mut self, now: u64, next: Option<u64>) -> Option<u64> {
      let at = next?.min(now.saturating_add(u64::from(CHECK_MS)));
      if self.at.is_some_and(|waiting| waiting <= at) {
         return None;
      }
      self.at = Some(at);
      self.generation = self.generation.wrapping_add(1);
      Some(self.generation)
   }

   #[must_use]
   pub fn delay(&self, generation: u64, now: u64) -> Option<u32> {
      if generation != self.generation {
         return None;
      }
      let wait = self.at?.saturating_sub(now).clamp(1, u64::from(CHECK_MS));
      u32::try_from(wait).ok()
   }

   pub fn finish(&mut self, generation: u64) -> bool {
      generation == self.generation && self.at.take().is_some()
   }
}

/// The original's choices, in its order.
pub const PRESETS: [&str; 5] = ["In 30 minutes", "In 1 hour", "In 3 hours", "This evening", "Tomorrow morning"];

const MINUTE: u64 = 60_000;
const DAY: u64 = 86_400_000;

/// Today's `hour` o'clock local time plus `days`, with the offset at the target time.
fn at_hour(now: u64, offset_at: &impl Fn(u64) -> i64, hour: u64, days: u64) -> u64 {
   let shift = i128::from(offset_at(now)) * 1000;
   let local = i128::from(now) + shift;
   let midnight = local - local.rem_euclid(i128::from(DAY));
   let target = midnight + i128::from(hour * 3_600_000 + days * DAY);
   let as_timestamp = |ms: i128| {
      u64::try_from(ms.clamp(0, i128::from(u64::MAX))).unwrap_or_default()
   };
   let guessed = as_timestamp(target - shift);
   as_timestamp(target - i128::from(offset_at(guessed)) * 1000)
}

/// When preset `pick` comes due.
#[must_use]
pub fn preset(pick: usize, now: u64, offset_at: impl Fn(u64) -> i64) -> Option<u64> {
   match pick {
      0 => now.checked_add(30 * MINUTE),
      1 => now.checked_add(60 * MINUTE),
      2 => now.checked_add(180 * MINUTE),
      3 => {
         let today = at_hour(now, &offset_at, 18, 0);
         Some(if today > now { today } else { at_hour(now, &offset_at, 18, 1) })
      },
      4 => Some(at_hour(now, &offset_at, 9, 1)),
      _ => None,
   }
}

/// The first `limit` letters of `text`, as the original kept.
#[must_use]
pub fn cut(text: &str, limit: usize) -> String {
   text.chars().take(limit).collect()
}

/// Days since 1970 as a year, month and day (Howard Hinnant's civil calendar sum).
fn civil(days: i64) -> (i64, u32, u32) {
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let day_of_era = shifted - era * 146_097;
   let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let march_month = (5 * day_of_year + 2) / 153;
   let day = day_of_year - (153 * march_month + 2) / 5 + 1;
   let month = if march_month < 10 { march_month + 3 } else { march_month - 9 };
   let year = year_of_era + era * 400 + i64::from(month <= 2);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a day and month always fit")]
   (year, month as u32, day as u32)
}

/// `18/12/2026, 6:00 pm` in local time.
#[must_use]
pub fn clock(at: u64, offset: i64) -> String {
   #[expect(clippy::cast_possible_wrap, reason = "milliseconds since 1970 fit an i64 for ages")]
   let local = at as i64 / 1000 + offset;
   let (year, month, day) = civil(local.div_euclid(86_400));
   let seconds = local.rem_euclid(86_400);
   let (hour, minute) = (seconds / 3600, seconds % 3600 / 60);
   let half = if hour < 12 { "am" } else { "pm" };
   let shown = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{day}/{month}/{year}, {shown}:{minute:02} {half}")
}

fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if u32::from(letter) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(letter));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The list as JSON, ids as text so they keep every digit.
#[must_use]
pub fn save(list: &[Reminder]) -> String {
   let rows: Vec<String> = list
      .iter()
      .map(|reminder| {
         let guild = reminder.guild.map_or_else(|| "null".to_owned(), |guild| quote(&guild.to_string()));
         format!(
            "{{\"id\":{},\"messageId\":{},\"channelId\":{},\"guildId\":{guild},\"author\":{},\"content\":{},\"remindAt\":{}}}",
            quote(&format!("{}-{}", reminder.message, reminder.remind_at)),
            quote(&reminder.message.to_string()),
            quote(&reminder.channel.to_string()),
            quote(&reminder.author),
            quote(&reminder.content),
            reminder.remind_at,
         )
      })
      .collect();
   format!("[{}]", rows.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   /// 2026-12-18 10:00 in Sydney (UTC+11), as milliseconds since 1970.
   const NOW: u64 = 1_797_548_400_000;
   const SYDNEY: i64 = 11 * 3600;
   const HOUR: u64 = 3_600_000;

   fn reminder(message: u64, remind_at: u64) -> Reminder {
      Reminder {
         message,
         channel: 2,
         guild: None,
         author: String::new(),
         content: String::new(),
         remind_at,
      }
   }

   #[test]
   fn reads_the_clock() {
      assert_eq!(clock(NOW, SYDNEY), "18/12/2026, 10:00 am");
      assert_eq!(clock(0, 0), "1/1/1970, 12:00 am");
   }

   #[test]
   fn evening_is_today_until_six() {
      let evening = preset(3, NOW, |_| SYDNEY).unwrap();
      assert_eq!(clock(evening, SYDNEY), "18/12/2026, 6:00 pm");
      assert_eq!(preset(3, evening - 1, |_| SYDNEY), Some(evening));
      assert_eq!(preset(3, evening, |_| SYDNEY), Some(evening + DAY));
   }

   #[test]
   fn morning_is_tomorrow_at_nine() {
      assert_eq!(clock(preset(4, NOW, |_| SYDNEY).unwrap(), SYDNEY), "19/12/2026, 9:00 am");
      for (pick, minutes) in [30, 60, 180].into_iter().enumerate() {
         assert_eq!(
            preset(pick, NOW, |_| panic!("elapsed time needs no offset")),
            Some(NOW + minutes * MINUTE)
         );
      }
      assert_eq!(preset(5, NOW, |_| 0), None);
   }

   #[test]
   fn wall_clock_presets_follow_daylight_saving_changes() {
      let change_at = NOW + 16 * HOUR;
      for change in [-3_600, 3_600] {
         let offset = |at| if at < change_at { SYDNEY } else { SYDNEY + change };
         let tomorrow = preset(4, NOW, offset).unwrap();
         assert_eq!(clock(tomorrow, offset(tomorrow)), "19/12/2026, 9:00 am");
         let evening = preset(3, NOW + 9 * HOUR, offset).unwrap();
         assert_eq!(clock(evening, offset(evening)), "19/12/2026, 6:00 pm");
      }
   }

   #[test]
   fn merges_duplicate_slots_and_keeps_distinct_reminders() {
      let early = reminder(1, 30);
      let another = reminder(2, 30);
      let later = reminder(1, 90);
      let mut duplicate = early.clone();
      duplicate.content = "edited text".to_owned();
      let mut reminders =
         Reminders::new(vec![later.clone(), early.clone(), duplicate.clone(), another.clone()]);
      assert!(reminders.add(duplicate, |_| panic!("duplicate must not write")));
      assert_eq!(reminders.list(), &[early, another, later]);
   }

   #[test]
   fn retries_a_failed_due_write_and_delivers_once() {
      let early = reminder(1, 30);
      let later = reminder(1, 90_000);
      let mut reminders = Reminders::new(vec![later.clone(), early.clone()]);
      assert!(reminders.take_due(29, |_| panic!("nothing is due")).unwrap().is_empty());
      assert!(reminders.take_due(30, |_| false).is_none());
      assert_eq!(reminders.next(), Some(30));
      assert_eq!(
         reminders.take_due(31, |saved| saved == std::slice::from_ref(&later)).unwrap(),
         vec![early]
      );
      assert!(reminders.take_due(31, |_| panic!("already delivered")).unwrap().is_empty());
      assert_eq!(reminders.list(), &[later]);
   }

   #[test]
   fn failed_edits_keep_the_list_and_cancel_uses_the_saved_slot() {
      let saved = reminder(1, 30);
      let mut reminders = Reminders::default();
      assert!(!reminders.add(saved.clone(), |_| false));
      assert!(reminders.list().is_empty());
      assert!(reminders.add(saved.clone(), |_| true));
      let mut shown = saved.clone();
      shown.content = "stale preview".to_owned();
      assert!(!reminders.cancel(&shown, |_| false));
      assert_eq!(reminders.list(), &[saved]);
      assert!(reminders.cancel(&shown, <[Reminder]>::is_empty));
      assert!(reminders.cancel(&shown, |_| panic!("already cancelled")));
      assert_eq!(reminders.next(), None);
   }

   #[test]
   fn overdue_banners_are_paced_and_the_rest_survive_a_restart() {
      let mut reminders = Reminders::new((1..=53).map(|message| reminder(message, 5)).collect());
      let mut persisted = Vec::new();
      let first = reminders.take_due(10, |saved| {
         persisted = saved.to_vec();
         true
      }).unwrap();
      assert_eq!(first.iter().map(|reminder| reminder.message).collect::<Vec<_>>(), [1, 2, 3]);
      assert_eq!(reminders.next(), Some(5_010));
      assert!(
         reminders.take_due(5_009, |_| panic!("first batch is still showing")).unwrap().is_empty()
      );
      assert_eq!(reminders.take_due(5_010, |_| true).unwrap()[0].message, 4);

      let mut reopened = Reminders::new(persisted);
      let mut delivered = first;
      for batch in 1..=17 {
         delivered.extend(reopened.take_due(10 + batch * BATCH_GAP_MS, |_| true).unwrap());
      }
      assert_eq!(delivered, (1..=53).map(|message| reminder(message, 5)).collect::<Vec<_>>());
      assert_eq!(reopened.next(), None);
   }

   #[test]
   fn a_clock_rollback_does_not_keep_the_previous_banner_pause() {
      let mut reminders = Reminders::new(vec![reminder(1, 3), reminder(2, 5)]);
      assert_eq!(reminders.take_due(4, |_| true).unwrap().len(), 1);
      assert_eq!(reminders.next(), Some(5_004));
      assert!(reminders.take_due(2, |_| panic!("clock changed")).unwrap().is_empty());
      assert_eq!(reminders.next(), Some(5));
   }

   #[test]
   fn later_edits_reuse_the_wait_and_an_earlier_reminder_supersedes_it() {
      let mut wake = Wake::default();
      assert!(wake.plan(0, None).is_none());
      let old = wake.plan(0, Some(70_000)).unwrap();
      assert_eq!(wake.delay(old, 0), Some(CHECK_MS));
      assert!(wake.plan(10, Some(60_000)).is_none());
      assert!(wake.plan(20, None).is_none());
      let earlier = wake.plan(30, Some(130)).unwrap();
      assert_eq!(wake.delay(old, 30), None);
      assert!(!wake.finish(old));
      assert_eq!(wake.delay(earlier, 30), Some(100));
      assert_eq!(wake.delay(earlier, 200), Some(1));
      assert!(wake.finish(earlier));
      assert!(!wake.finish(earlier));
      assert_eq!(wake.delay(earlier, 200), None);
   }

   #[test]
   fn saves_as_json() {
      let one = Reminder { message: 7, channel: 8, guild: None, author: "a\"b".to_owned(), content: "hi\n".to_owned(), remind_at: 9 };
      assert_eq!(
         save(&[one]),
         r#"[{"id":"7-9","messageId":"7","channelId":"8","guildId":null,"author":"a\"b","content":"hi\n","remindAt":9}]"#
      );
      assert_eq!(cut("abcdef", 3), "abc");
   }
}
