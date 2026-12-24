//! Which direct messages are waiting on you, kept apart from the host so it can be tested.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

/// Most DMs tracked at once.
pub const MOST_DMS: usize = 1000;
/// Most manual clears remembered.
pub const MOST_CLEARED: usize = 1000;
/// The orange the original paints a ghost when the last message asks something.
pub const QUESTION: u32 = 0xff_80_00;
/// Discord's first second, in milliseconds since the Unix epoch.
const EPOCH_MS: u64 = 1_420_070_400_000;

/// The newest message in a DM, as far as it matters here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
   pub id:       u64,
   pub mine:     bool,
   pub bot:      bool,
   pub question: bool,
   /// Milliseconds since the Unix epoch.
   pub at:       u64,
}

/// One DM or group DM.
#[derive(Clone, Debug, Default)]
pub struct Dm {
   /// The other person in a one to one DM.
   pub user:   Option<u64>,
   pub group:  bool,
   pub name:   String,
   pub avatar: Option<String>,
   /// The id READY gave for the newest message, before its words are known.
   pub newest: u64,
   pub last:   Option<Last>,
}

/// The settings that decide what counts.
#[derive(Clone, Debug, Default)]
pub struct Rules {
   pub exempt:        BTreeSet<u64>,
   pub ignore_groups: bool,
   pub ignore_bots:   bool,
   /// Zero means no limit.
   pub max_ms:        u64,
}

/// Every tracked DM and the ones cleared by hand.
#[derive(Default)]
pub struct Ghosts {
   pub dms:     BTreeMap<u64, Dm>,
   /// Channel to the message it was cleared at. A newer message lifts the clear.
   pub cleared: BTreeMap<u64, u64>,
}

/// When a snowflake was made, in milliseconds since the Unix epoch.
pub fn made_at(id: u64) -> u64 {
   (id >> 22) + EPOCH_MS
}

/// The comma separated channel ids the original takes; spaces and new lines work too.
pub fn parse_exempt(text: &str) -> BTreeSet<u64> {
   text.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|id| id.trim().parse().ok()).take(MOST_DMS).collect()
}

impl Ghosts {
   /// Adds or refreshes a DM, keeping what is already known about its last message.
   pub fn add(&mut self, channel: u64, dm: Dm) {
      if let Some(known) = self.dms.get_mut(&channel) {
         let last = known.last.take();
         *known = Dm { last, ..dm };
         return;
      }
      if self.dms.len() >= MOST_DMS {
         let Some(oldest) = self.dms.iter().min_by_key(|(_, d)| d.newest).map(|(id, _)| *id) else { return };
         self.dms.remove(&oldest);
         self.cleared.remove(&oldest);
      }
      self.dms.insert(channel, dm);
   }

   pub fn remove(&mut self, channel: u64) {
      self.dms.remove(&channel);
      self.cleared.remove(&channel);
   }

   /// A message arrived or was looked up. Returns false for a channel that is not tracked.
   pub fn message(&mut self, channel: u64, last: Last) -> bool {
      let Some(dm) = self.dms.get_mut(&channel) else { return false };
      if dm.last.as_ref().is_some_and(|known| known.id > last.id) {
         return true;
      }
      dm.newest = dm.newest.max(last.id);
      if last.mine || self.cleared.get(&channel).is_some_and(|at| *at != last.id) {
         self.cleared.remove(&channel);
      }
      dm.last = Some(last);
      true
   }

   /// The newest message went away; what came before it is not known.
   pub fn deleted(&mut self, channel: u64, message: u64) -> bool {
      let Some(dm) = self.dms.get_mut(&channel) else { return false };
      if dm.last.as_ref().is_some_and(|last| last.id == message) {
         dm.last = None;
         return true;
      }
      false
   }

   /// Whether `channel` is waiting on you right now.
   pub fn is_ghost(&self, channel: u64, rules: &Rules, now: u64) -> bool {
      let Some(dm) = self.dms.get(&channel) else { return false };
      let Some(last) = &dm.last else { return false };
      let inactive = rules.max_ms > 0 && now.saturating_sub(last.at) > rules.max_ms;
      !last.mine
         && !rules.exempt.contains(&channel)
         && !(rules.ignore_groups && dm.group)
         && !(rules.ignore_bots && last.bot)
         && !inactive
         && self.cleared.get(&channel) != Some(&last.id)
   }

   /// Every waiting DM, newest first.
   pub fn ghosts(&self, rules: &Rules, now: u64) -> Vec<u64> {
      let mut found: Vec<u64> = self.dms.keys().copied().filter(|c| self.is_ghost(*c, rules, now)).collect();
      found.sort_by_key(|c| std::cmp::Reverse(self.dms[c].newest));
      found
   }

   /// The waiting one to one DM with `user`, if there is one.
   pub fn ghost_with(&self, user: u64, rules: &Rules, now: u64) -> Option<u64> {
      self.dms.iter().find(|(c, dm)| dm.user == Some(user) && !dm.group && self.is_ghost(**c, rules, now)).map(|(c, _)| *c)
   }

   /// Clears `channel` until someone writes again. Returns false when it was not waiting.
   pub fn clear(&mut self, channel: u64, rules: &Rules, now: u64) -> bool {
      if !self.is_ghost(channel, rules, now) {
         return false;
      }
      let Some(id) = self.dms.get(&channel).and_then(|dm| dm.last.as_ref()).map(|l| l.id) else { return false };
      if self.cleared.len() >= MOST_CLEARED && !self.cleared.contains_key(&channel) {
         let Some(first) = self.cleared.keys().next().copied() else { return false };
         self.cleared.remove(&first);
      }
      self.cleared.insert(channel, id);
      true
   }

   /// The DMs worth looking up at start: the newest ones whose last message is not known yet.
   pub fn unknown(&self, rules: &Rules, most: usize) -> Vec<u64> {
      let mut found: Vec<(u64, u64)> = self
         .dms
         .iter()
         .filter(|(c, dm)| dm.last.is_none() && dm.newest != 0 && !rules.exempt.contains(c) && !(rules.ignore_groups && dm.group))
         .map(|(c, dm)| (dm.newest, *c))
         .collect();
      found.sort_unstable_by(|a, b| b.cmp(a));
      found.into_iter().take(most).map(|(_, c)| c).collect()
   }
}

/// The server list hint: the original's tooltip words.
pub fn hint(names: &[String]) -> String {
   match names.len() {
      0 => "No Ghosted Users".to_owned(),
      1..=5 => names.join(", "),
      n => format!("{n} Ghosted Users"),
   }
}

/// MM/DD/YY, as the original's list shows it, at `offset` seconds east of UTC.
pub fn date(ms: u64, offset: i32) -> String {
   let days = (ms as i64 / 1000 + i64::from(offset)).div_euclid(86_400);
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!("{month:02}/{day:02}/{:02}", year.rem_euclid(100))
}

#[cfg(test)]
mod tests {
   use super::*;

   const ME: u64 = 1;
   const DM: u64 = 500;
   const FRIEND: u64 = 7;

   fn said(id: u64, mine: bool, words: &str) -> Last {
      Last { id, mine, bot: false, question: words.contains('?'), at: made_at(id) }
   }

   fn one() -> Ghosts {
      let mut ghosts = Ghosts::default();
      ghosts.add(DM, Dm { user: Some(FRIEND), newest: 10, ..Dm::default() });
      ghosts
   }

   #[test]
   fn waits_until_you_answer_and_clear_lasts_until_they_write() {
      let rules = Rules::default();
      let mut ghosts = one();
      assert!(!ghosts.is_ghost(DM, &rules, 0), "nothing known yet");
      ghosts.message(DM, said(10 << 22, false, "you there?"));
      let now = made_at(10 << 22);
      assert_eq!(ghosts.ghosts(&rules, now), vec![DM]);
      assert_eq!(ghosts.ghost_with(FRIEND, &rules, now), Some(DM));
      assert!(ghosts.dms[&DM].last.as_ref().unwrap().question);
      assert!(ghosts.clear(DM, &rules, now));
      assert!(!ghosts.is_ghost(DM, &rules, now));
      ghosts.message(DM, said(9 << 22, false, "late copy"));
      assert!(!ghosts.is_ghost(DM, &rules, now), "an older message changes nothing");
      ghosts.message(DM, said(11 << 22, false, "hello"));
      assert!(ghosts.is_ghost(DM, &rules, now), "a new message lifts the clear");
      ghosts.message(DM, said(12 << 22, true, "hi"));
      assert!(!ghosts.is_ghost(DM, &rules, now) && ghosts.cleared.is_empty());
      assert!(!ghosts.clear(DM, &rules, now));
      let _ = ME;
   }

   #[test]
   fn rules_leave_out_exempt_groups_bots_and_old_ones() {
      let mut ghosts = one();
      ghosts.add(600, Dm { group: true, newest: 20, ..Dm::default() });
      ghosts.message(DM, Last { bot: true, ..said(10 << 22, false, "x") });
      ghosts.message(600, said(20 << 22, false, "x"));
      let now = made_at(20 << 22);
      let all = Rules::default();
      assert_eq!(ghosts.ghosts(&all, now), vec![600, DM]);
      let rules = Rules { ignore_bots: true, ignore_groups: true, ..Rules::default() };
      assert!(ghosts.ghosts(&rules, now).is_empty());
      let rules = Rules { exempt: parse_exempt(" 600,\n500 , x"), ..Rules::default() };
      assert!(ghosts.ghosts(&rules, now).is_empty());
      let rules = Rules { max_ms: 1, ..Rules::default() };
      assert_eq!(ghosts.ghosts(&rules, now), vec![600]);
      assert!(ghosts.deleted(600, 20 << 22));
      assert!(ghosts.ghosts(&all, now) == vec![DM]);
      assert_eq!(ghosts.unknown(&all, 5), vec![600]);
   }

   #[test]
   fn words_dates_and_caps() {
      assert_eq!(hint(&[]), "No Ghosted Users");
      assert_eq!(hint(&["a".into(), "b".into()]), "a, b");
      assert_eq!(hint(&vec![String::new(); 6]), "6 Ghosted Users");
      assert_eq!(date(1_765_411_200_000, 0), "12/11/25");
      assert_eq!(date(1_765_411_200_000, -3600), "12/10/25");
      assert_eq!(made_at(0), EPOCH_MS);
      let mut ghosts = Ghosts::default();
      for c in 0..(MOST_DMS as u64 + 5) {
         ghosts.add(c, Dm { newest: c, ..Dm::default() });
      }
      assert_eq!(ghosts.dms.len(), MOST_DMS);
      assert!(!ghosts.dms.contains_key(&0));
   }
}
