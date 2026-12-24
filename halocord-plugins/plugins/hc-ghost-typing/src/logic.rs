//! The typing loop, limits and wording of TestCord's GhostTyping. Only std, so
//! the tests run on the host. Times are milliseconds since the Unix epoch.

/// Wait after your own message before the indicator comes back.
pub const REARM_DELAY: u64 = 350;
/// Smallest gap between two requests, whatever channels they are for.
pub const GLOBAL_GAP: u64 = 80;
/// Smallest gap between two requests for one channel after a message.
pub const MIN_PING_GAP: u64 = 1000;
/// Refusals in a row before a channel is given up on.
pub const MAX_REFUSALS: u32 = 3;
/// Most channels kept on disk.
pub const MAX_SAVED: usize = 200;

/// Discord's ADMINISTRATOR, VIEW_CHANNEL and SEND_MESSAGES bits.
const ADMINISTRATOR: u64 = 1 << 3;
const VIEW_AND_SEND: u64 = 1 << 10 | 1 << 11;

/// `value` between `min` and `max`, or `fallback` when it is not a number.
#[must_use]
pub fn within(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
   if value.is_finite() {
      value.clamp(min, max)
   } else {
      fallback
   }
}

/// The gap between beats, kept where Discord never drops the indicator.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped to 3 to 9 s"
)]
pub fn interval(seconds: f64) -> u64 {
   (within(seconds, 3.0, 9.0, 8.0) * 1000.0) as u64
}

/// How many channels may be on at once.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped to 1 to 100"
)]
pub fn most(setting: f64) -> usize {
   within(setting, 1.0, 100.0, 30.0) as usize
}

/// How long a channel stays on, or none for ever.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped to a day"
)]
pub fn auto_stop(minutes: f64) -> Option<u64> {
   let limit = (within(minutes, 0.0, 1440.0, 0.0) * 60_000.0) as u64;
   (limit > 0).then_some(limit)
}

/// Whether people type in this kind of channel. Categories, directories, forums
/// and media channels are out; an unknown kind is given the benefit of the doubt.
#[must_use]
pub fn typable(kind: Option<i64>) -> bool {
   !matches!(kind, Some(4 | 14 | 15 | 16))
}

/// The gap between the first beats of `count` channels, at most `cap`.
#[must_use]
pub fn spacing(cap: u64, interval: u64, count: usize) -> u64 {
   cap.min(interval / (count.max(1) as u64))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
   Added,
   Exists,
   Limit,
   Invalid,
}

/// What a due timer should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
   /// Nothing: the timer was replaced, or the beat was put off.
   Rest,
   /// The channel ran out its time and is off now.
   Expired(u64),
   /// Ask Discord after `wait`, if `ready` still says so.
   Send { channel: u64, ghost: u64, wait: u64 },
}

/// How a request went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
   Sent,
   /// 403 or 404.
   Refused,
   /// 429, with the seconds to wait and whether it covers every request.
   Limited {
      seconds: f64,
      everywhere: bool,
   },
   /// Offline, a server error and the like: the next beat tries again.
   Failed,
}

#[derive(Clone, Debug)]
struct Beat {
   channel: u64,
   /// Tells this entry from a later one for the same channel.
   ghost: u64,
   started: u64,
   last: u64,
   refusals: u32,
   asking: bool,
   rearm: bool,
   blocked: u64,
   timer: u64,
   due: u64,
}

/// Every channel that is on, in the order they were switched on.
#[derive(Default)]
pub struct Ghosts {
   beats: Vec<Beat>,
   pub paused: bool,
   next_slot: u64,
   blocked: u64,
   count: u64,
   /// Timers set since the host last collected them.
   pub waiting: Vec<u64>,
}

impl Ghosts {
   #[must_use]
   pub fn len(&self) -> usize {
      self.beats.len()
   }

   #[must_use]
   pub fn has(&self, channel: u64) -> bool {
      self.beats.iter().any(|beat| beat.channel == channel)
   }

   #[must_use]
   pub fn channels(&self) -> Vec<u64> {
      self.beats.iter().map(|beat| beat.channel).collect()
   }

   fn at(&self, channel: u64) -> Option<usize> {
      self.beats.iter().position(|beat| beat.channel == channel)
   }

   fn next(&mut self) -> u64 {
      self.count += 1;
      self.count
   }

   /// Replaces the channel's timer, never landing inside a rate limit.
   fn set(&mut self, at: usize, now: u64, delay: u64) {
      let timer = self.next();
      let everywhere = self.blocked;
      let beat = &mut self.beats[at];
      beat.timer = timer;
      beat.due = (now + delay).max(beat.blocked).max(everywhere);
      self.waiting.push(timer);
   }

   pub fn start(
      &mut self,
      channel: u64,
      kind: Option<i64>,
      most: usize,
      now: u64,
      delay: u64,
   ) -> Start {
      if self.has(channel) {
         return Start::Exists;
      }
      if !typable(kind) {
         return Start::Invalid;
      }
      if self.len() >= most {
         return Start::Limit;
      }
      let ghost = self.next();
      self.beats.push(Beat {
         channel,
         ghost,
         started: now,
         last: 0,
         refusals: 0,
         asking: false,
         rearm: false,
         blocked: 0,
         timer: 0,
         due: 0,
      });
      self.set(self.beats.len() - 1, now, delay);
      Start::Added
   }

   /// Switches these channels off and says how many were on.
   pub fn stop(&mut self, channels: &[u64]) -> usize {
      let before = self.len();
      self.beats.retain(|beat| !channels.contains(&beat.channel));
      before - self.len()
   }

   /// Pauses or resumes everything. False when it already was.
   pub fn pause(&mut self, paused: bool, now: u64, interval: u64) -> bool {
      if self.paused == paused {
         return false;
      }
      self.paused = paused;
      self.refresh(now, interval);
      true
   }

   /// Beats every channel again shortly: after a reconnect or a resume.
   pub fn refresh(&mut self, now: u64, interval: u64) {
      if self.paused {
         return;
      }
      let gap = spacing(250, interval, self.len());
      for at in 0..self.len() {
         if !self.beats[at].asking {
            self.set(at, now, 400 + at as u64 * gap);
         }
      }
   }

   /// Your message cleared the indicator, so bring it back.
   pub fn rearm(&mut self, channel: u64, now: u64) {
      let Some(at) = self.at(channel) else {
         return;
      };
      if self.beats[at].asking {
         self.beats[at].rearm = true;
         return;
      }
      let since = now.saturating_sub(self.beats[at].last);
      self.set(at, now, REARM_DELAY.max(MIN_PING_GAP.saturating_sub(since)));
   }

   /// Beats the channel now. False when it is not on, so a single request is due.
   pub fn ping(&mut self, channel: u64, now: u64) -> bool {
      let Some(at) = self.at(channel) else {
         return false;
      };
      if !self.beats[at].asking {
         self.set(at, now, 0);
      }
      true
   }

   /// When `timer` is due, or none once it was replaced or its channel is off.
   #[must_use]
   pub fn due(&self, timer: u64) -> Option<u64> {
      self
         .beats
         .iter()
         .find(|beat| beat.timer == timer)
         .map(|beat| beat.due)
   }

   /// Whether a rate limit covers every request at `now`.
   #[must_use]
   pub fn held(&self, now: u64) -> bool {
      self.blocked > now
   }

   /// Runs a due timer. `ready` is false before Discord has signed in.
   pub fn tick(
      &mut self,
      timer: u64,
      now: u64,
      interval: u64,
      auto_stop: Option<u64>,
      ready: bool,
   ) -> Step {
      let Some(at) = self.beats.iter().position(|beat| beat.timer == timer) else {
         return Step::Rest;
      };
      if self.beats[at].blocked.max(self.blocked) > now {
         self.set(at, now, 0);
         return Step::Rest;
      }
      let beat = &self.beats[at];
      if auto_stop.is_some_and(|limit| now.saturating_sub(beat.started) >= limit) {
         return Step::Expired(self.beats.remove(at).channel);
      }
      if self.paused || !ready {
         self.set(at, now, interval);
         return Step::Rest;
      }
      let slot = self.next_slot.max(self.blocked).max(now);
      self.next_slot = slot + GLOBAL_GAP;
      let beat = &mut self.beats[at];
      beat.asking = true;
      Step::Send {
         channel: beat.channel,
         ghost: beat.ghost,
         wait: slot - now,
      }
   }

   /// Whether to go ahead with a request after its wait. A pause or a rate limit
   /// that arrived meanwhile puts it off by one beat.
   pub fn go(&mut self, ghost: u64, now: u64, interval: u64) -> bool {
      let Some(at) = self.beats.iter().position(|beat| beat.ghost == ghost) else {
         return false;
      };
      if self.paused || self.beats[at].blocked.max(self.blocked) > now {
         self.beats[at].asking = false;
         self.set(at, now, interval);
         return false;
      }
      true
   }

   /// Takes the answer to a request that began at `began` and plans the next
   /// beat. True when the channel was given up on. `jitter` only shortens the gap.
   pub fn answer(
      &mut self,
      ghost: u64,
      answer: Answer,
      began: u64,
      now: u64,
      interval: u64,
      jitter: u64,
   ) -> bool {
      let Some(at) = self.beats.iter().position(|beat| beat.ghost == ghost) else {
         if let Answer::Limited {
            seconds,
            everywhere: true,
         } = answer
         {
            self.blocked = self.blocked.max(now + back_off(seconds, interval));
         }
         return false;
      };
      let beat = &mut self.beats[at];
      beat.asking = false;
      match answer {
         Answer::Sent => {
            beat.refusals = 0;
            beat.last = now;
         }
         Answer::Refused => {
            beat.refusals += 1;
            if beat.refusals >= MAX_REFUSALS {
               self.beats.remove(at);
               return true;
            }
         }
         Answer::Limited {
            seconds,
            everywhere,
         } => {
            let wait = back_off(seconds, interval);
            beat.blocked = now + wait;
            if everywhere {
               self.blocked = self.blocked.max(now + wait);
            }
            self.set(at, now, wait);
            return false;
         }
         Answer::Failed => {}
      }
      let beat = &mut self.beats[at];
      if std::mem::take(&mut beat.rearm) {
         self.set(at, now, REARM_DELAY);
         return false;
      }
      let spent = now.saturating_sub(began) + jitter;
      self.set(at, now, interval.saturating_sub(spent).max(1000));
      false
   }
}

#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped to a day"
)]
fn back_off(seconds: f64, interval: u64) -> u64 {
   interval.max((within(seconds, 0.0, 86_400.0, 5.0) * 1000.0) as u64 + 250)
}

/// Keeps ids that look like Discord's, once each.
#[must_use]
pub fn clean(ids: impl IntoIterator<Item = String>) -> Vec<u64> {
   let mut kept: Vec<u64> = Vec::new();
   for id in ids {
      let digits = (5..=25).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
      if let Some(id) = digits.then(|| id.parse().ok()).flatten()
         && !kept.contains(&id)
      {
         kept.push(id);
      }
   }
   kept.truncate(MAX_SAVED);
   kept
}

/// What is saved: the channels and when.
#[must_use]
pub fn saved(channels: &[u64], now: u64) -> String {
   let ids: Vec<String> = channels.iter().map(|id| format!("\"{id}\"")).collect();
   format!(
      "{{\"v\":1,\"channels\":[{}],\"updatedAt\":{now}}}",
      ids.join(",")
   )
}

/// One permission overwrite. `member` is true for a person, false for a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
   pub id: u64,
   pub member: bool,
   pub allow: u64,
   pub deny: u64,
}

/// What you may do in a server before a channel's own rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
   pub base: u64,
   pub owner: bool,
   pub roles: Vec<u64>,
   /// False when your roles there were not cached, so nothing is ruled out.
   pub known: bool,
}

/// Whether you can see a channel and write in it. `guild` is also the
/// @everyone role's id.
#[must_use]
pub fn can_type(access: &Access, guild: u64, me: u64, rules: &[Overwrite]) -> bool {
   if !access.known || access.owner || access.base & ADMINISTRATOR != 0 {
      return true;
   }
   let mut perms = access.base;
   if let Some(all) = rules.iter().find(|rule| !rule.member && rule.id == guild) {
      perms = (perms & !all.deny) | all.allow;
   }
   let (mut allow, mut deny) = (0, 0);
   for rule in rules
      .iter()
      .filter(|rule| !rule.member && rule.id != guild && access.roles.contains(&rule.id))
   {
      allow |= rule.allow;
      deny |= rule.deny;
   }
   perms = (perms & !deny) | allow;
   if let Some(mine) = rules.iter().find(|rule| rule.member && rule.id == me) {
      perms = (perms & !mine.deny) | mine.allow;
   }
   perms & VIEW_AND_SEND == VIEW_AND_SEND
}

#[must_use]
pub fn channels(count: usize) -> String {
   format!("{count} channel{}", if count == 1 { "" } else { "s" })
}

/// A channel's name on its own: `#general`, `@Sam` or a group's name.
#[must_use]
pub fn label(id: u64, kind: Option<i64>, name: Option<&str>) -> String {
   match (kind, name) {
      (None, _) => format!("unknown channel ({id})"),
      (Some(1), name) => format!("@{}", name.unwrap_or("unknown user")),
      (Some(3), name) => name.unwrap_or("Group DM").to_owned(),
      (Some(_), name) => format!("#{}", name.unwrap_or("unknown")),
   }
}

/// A channel's name with where it is: `#general, My server` or `@Sam (DM)`.
#[must_use]
pub fn describe(label: &str, kind: Option<i64>, server: Option<&str>) -> String {
   match (kind, server) {
      (Some(1 | 3), _) => format!("{label} (DM)"),
      (Some(_), Some(server)) => format!("{label}, {server}"),
      _ => label.to_owned(),
   }
}

/// The message box button's tooltip.
#[must_use]
pub fn tooltip(here: bool, total: usize, paused: bool) -> String {
   if paused {
      return format!("Paused · {total} total");
   }
   let place = if here { "On here" } else { "Off here" };
   if total > usize::from(here) {
      format!("{place} · {total} total")
   } else {
      place.to_owned()
   }
}

#[must_use]
pub fn limit_note(most: usize) -> String {
   format!(
      "Ghost Typing limit reached ({most}). Stop a channel first or raise the limit in the \
       plugin settings."
   )
}

/// The notice after switching on a server or category.
#[must_use]
pub fn scope_on(added: usize, limited: bool, total: usize, most: usize, place: &str) -> String {
   if total == 0 {
      format!("No channels to ghost-type in {place}")
   } else if limited {
      format!("Ghost Typing on in {added}/{total} channels of {place}, limit of {most} reached")
   } else {
      format!("Ghost Typing on in {} of {place}", channels(added))
   }
}

/// The notice after switching off a server or category.
#[must_use]
pub fn scope_off(removed: usize, place: &str) -> String {
   if removed == 0 {
      format!("Nothing was active in {place}")
   } else {
      format!("Ghost Typing off in {} of {place}", channels(removed))
   }
}

#[must_use]
pub fn all_off(removed: usize) -> String {
   if removed == 0 {
      "Ghost Typing wasn't active anywhere".to_owned()
   } else {
      format!("Ghost Typing off in {}", channels(removed))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const BEAT: u64 = 8000;

   fn one() -> Ghosts {
      let mut ghosts = Ghosts::default();
      assert_eq!(ghosts.start(7, Some(0), 30, 1000, 0), Start::Added);
      ghosts
   }

   fn timer(ghosts: &mut Ghosts) -> u64 {
      ghosts
         .waiting
         .drain(..)
         .next_back()
         .expect("a timer was set")
   }

   /// Runs the newest timer when it is due and returns the time and the ghost.
   fn send(ghosts: &mut Ghosts) -> (u64, u64) {
      let timer = timer(ghosts);
      let due = ghosts.due(timer).expect("the timer is live");
      match ghosts.tick(timer, due, BEAT, None, true) {
         Step::Send { ghost, wait, .. } => (due + wait, ghost),
         other => panic!("expected a request, got {other:?}"),
      }
   }

   #[test]
   fn settings_stay_in_range() {
      assert_eq!(
         [
            interval(8.0),
            interval(1.0),
            interval(30.0),
            interval(f64::NAN)
         ],
         [8000, 3000, 9000, 8000]
      );
      assert_eq!([most(30.9), most(0.0), most(500.0)], [30, 1, 100]);
      assert_eq!(
         [auto_stop(0.0), auto_stop(-3.0), auto_stop(2.0)],
         [None, None, Some(120_000)]
      );
      assert_eq!(auto_stop(99_999.0), Some(86_400_000));
   }

   #[test]
   fn starting_answers_like_the_original() {
      let mut ghosts = one();
      assert_eq!(ghosts.start(7, Some(0), 30, 0, 0), Start::Exists);
      assert_eq!(ghosts.start(8, Some(15), 30, 0, 0), Start::Invalid);
      assert_eq!(ghosts.start(8, None, 1, 0, 0), Start::Limit);
      assert_eq!(ghosts.start(8, None, 2, 0, 0), Start::Added);
      assert_eq!(ghosts.stop(&[7, 9]), 1);
      assert_eq!(ghosts.channels(), [8]);
   }

   #[test]
   fn beats_keep_their_cadence() {
      let mut ghosts = one();
      let (at, ghost) = send(&mut ghosts);
      assert!(ghosts.go(ghost, at, BEAT));
      assert!(!ghosts.answer(ghost, Answer::Sent, at, at + 200, BEAT, 100));
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + BEAT - 100));
   }

   #[test]
   fn requests_are_spread_out() {
      let mut ghosts = one();
      ghosts.start(8, Some(0), 30, 1000, 0);
      let timers: Vec<u64> = ghosts.waiting.drain(..).collect();
      let waits: Vec<Step> = timers
         .iter()
         .map(|timer| ghosts.tick(*timer, 1000, BEAT, None, true))
         .collect();
      assert!(matches!(waits[0], Step::Send { wait: 0, .. }));
      assert!(matches!(
         waits[1],
         Step::Send {
            wait: GLOBAL_GAP,
            ..
         }
      ));
   }

   #[test]
   fn three_refusals_give_up() {
      let mut ghosts = one();
      for turn in 1..=3 {
         let (at, ghost) = send(&mut ghosts);
         assert_eq!(
            ghosts.answer(ghost, Answer::Refused, at, at, BEAT, 0),
            turn == 3
         );
      }
      assert_eq!(ghosts.len(), 0);
   }

   #[test]
   fn a_success_forgives_refusals() {
      let mut ghosts = one();
      for answer in [
         Answer::Refused,
         Answer::Refused,
         Answer::Sent,
         Answer::Refused,
      ] {
         let (at, ghost) = send(&mut ghosts);
         assert!(!ghosts.answer(ghost, answer, at, at, BEAT, 0));
      }
      assert_eq!(ghosts.len(), 1);
   }

   #[test]
   fn rate_limits_are_waited_out() {
      let mut ghosts = one();
      let (at, ghost) = send(&mut ghosts);
      let limited = Answer::Limited {
         seconds: 20.0,
         everywhere: true,
      };
      ghosts.answer(ghost, limited, at, at, BEAT, 0);
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + 20_250));
      assert!(ghosts.held(at + 20_000) && !ghosts.held(at + 20_250));
      ghosts.start(8, Some(0), 30, at, 0);
      let other = timer(&mut ghosts);
      assert_eq!(ghosts.due(other), Some(at + 20_250));
      ghosts.ping(7, at);
      let pinged = timer(&mut ghosts);
      assert_eq!(ghosts.due(pinged), Some(at + 20_250));
   }

   #[test]
   fn a_short_rate_limit_still_waits_a_beat() {
      assert_eq!(back_off(1.0, BEAT), BEAT);
      assert_eq!(back_off(f64::NAN, 3000), 5250);
   }

   #[test]
   fn a_message_brings_it_back() {
      let mut ghosts = one();
      let (at, ghost) = send(&mut ghosts);
      ghosts.rearm(7, at);
      ghosts.answer(ghost, Answer::Sent, at, at, BEAT, 0);
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + REARM_DELAY));
      ghosts.rearm(7, at + 100);
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + 1000));
      ghosts.rearm(7, at + 5000);
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + 5000 + REARM_DELAY));
   }

   #[test]
   fn pausing_keeps_the_list() {
      let mut ghosts = one();
      assert!(ghosts.pause(true, 1000, BEAT));
      assert!(!ghosts.pause(true, 1000, BEAT));
      let first = timer(&mut ghosts);
      assert_eq!(ghosts.tick(first, 1000, BEAT, None, true), Step::Rest);
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(1000 + BEAT));
      assert!(ghosts.pause(false, 2000, BEAT));
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(2400));
      assert_eq!(ghosts.len(), 1);
   }

   #[test]
   fn a_pause_during_the_wait_puts_the_request_off() {
      let mut ghosts = one();
      let (at, ghost) = send(&mut ghosts);
      ghosts.pause(true, at, BEAT);
      assert!(!ghosts.go(ghost, at, BEAT));
      let next = timer(&mut ghosts);
      assert_eq!(ghosts.due(next), Some(at + BEAT));
   }

   #[test]
   fn time_runs_out() {
      let mut ghosts = one();
      let first = timer(&mut ghosts);
      assert_eq!(
         ghosts.tick(first, 61_000, BEAT, Some(60_000), true),
         Step::Expired(7)
      );
      assert_eq!(ghosts.tick(first, 61_000, BEAT, None, true), Step::Rest);
   }

   #[test]
   fn an_old_request_leaves_a_new_start_alone() {
      let mut ghosts = one();
      let (at, ghost) = send(&mut ghosts);
      ghosts.stop(&[7]);
      ghosts.start(7, Some(0), 30, at, 0);
      let fresh = timer(&mut ghosts);
      assert!(!ghosts.go(ghost, at, BEAT));
      assert!(!ghosts.answer(ghost, Answer::Refused, at, at, BEAT, 0));
      assert_eq!(ghosts.due(fresh), Some(at));
   }

   #[test]
   fn saved_lists_are_cleaned() {
      let ids = ["12345", "12345", "abc", "12", "678901"].map(str::to_owned);
      assert_eq!(clean(ids), [12_345, 678_901]);
      assert_eq!(
         saved(&[1, 2], 9),
         r#"{"v":1,"channels":["1","2"],"updatedAt":9}"#
      );
   }

   #[test]
   fn permissions_need_view_and_send() {
      let access = Access {
         base: VIEW_AND_SEND,
         owner: false,
         roles: vec![5],
         known: true,
      };
      let rule = |id, member, allow, deny| Overwrite {
         id,
         member,
         allow,
         deny,
      };
      let closed = rule(1, false, 0, 1 << 11);
      assert!(can_type(&access, 1, 9, &[]));
      assert!(!can_type(&access, 1, 9, &[closed]));
      assert!(can_type(
         &access,
         1,
         9,
         &[closed, rule(5, false, 1 << 11, 0)]
      ));
      assert!(!can_type(&access, 1, 9, &[rule(9, true, 0, 1 << 10)]));
      assert!(can_type(
         &Access {
            owner: true,
            ..access.clone()
         },
         1,
         9,
         &[closed]
      ));
      assert!(can_type(
         &Access {
            known: false,
            ..access
         },
         1,
         9,
         &[closed]
      ));
   }

   #[test]
   fn wording_matches_the_original() {
      assert_eq!(tooltip(true, 1, false), "On here");
      assert_eq!(tooltip(true, 3, false), "On here · 3 total");
      assert_eq!(tooltip(false, 0, false), "Off here");
      assert_eq!(tooltip(false, 1, false), "Off here · 1 total");
      assert_eq!(tooltip(true, 2, true), "Paused · 2 total");
      assert_eq!(describe("#a", Some(0), Some("Home")), "#a, Home");
      assert_eq!(
         describe(&label(3, Some(1), Some("Sam")), Some(1), None),
         "@Sam (DM)"
      );
      assert_eq!(
         describe(&label(3, None, None), None, None),
         "unknown channel (3)"
      );
      assert_eq!(
         scope_on(1, false, 4, 30, "Home"),
         "Ghost Typing on in 1 channel of Home"
      );
      assert_eq!(
         scope_on(3, true, 9, 3, "Home"),
         "Ghost Typing on in 3/9 channels of Home, limit of 3 reached"
      );
      assert_eq!(scope_off(0, "Home"), "Nothing was active in Home");
      assert_eq!(all_off(2), "Ghost Typing off in 2 channels");
   }
}
