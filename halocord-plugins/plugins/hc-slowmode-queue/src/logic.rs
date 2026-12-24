//! Pure helpers for Slowmode Queue, kept apart so they can be tested without the host.

const ADMINISTRATOR: u64 = 1 << 3;
const MANAGE_CHANNELS: u64 = 1 << 4;
const MANAGE_MESSAGES: u64 = 1 << 13;
const BYPASS_SLOWMODE: u64 = 1 << 52;

/// One permission overwrite on a channel. `member` is true for a person, false for a role.
pub struct Overwrite {
   pub id:     u64,
   pub member: bool,
   pub allow:  u64,
   pub deny:   u64,
}

/// Whether slowmode leaves you alone in a channel, as Discord works it out. `base` is the
/// permissions of `@everyone` and every role you have, joined.
pub fn bypasses(
   owner: bool,
   base: u64,
   guild: u64,
   me: u64,
   roles: &[u64],
   over: &[Overwrite],
) -> bool {
   if owner || base & ADMINISTRATOR != 0 {
      return true;
   }
   let mut perms = base;
   if let Some(everyone) = over.iter().find(|o| !o.member && o.id == guild) {
      perms = (perms & !everyone.deny) | everyone.allow;
   }
   let (mut allow, mut deny) = (0, 0);
   for o in over.iter().filter(|o| !o.member && o.id != guild && roles.contains(&o.id)) {
      allow |= o.allow;
      deny |= o.deny;
   }
   perms = (perms & !deny) | allow;
   if let Some(mine) = over.iter().find(|o| o.member && o.id == me) {
      perms = (perms & !mine.deny) | mine.allow;
   }
   perms & (MANAGE_CHANNELS | MANAGE_MESSAGES | BYPASS_SLOWMODE) != 0
}

/// Milliseconds left before the next message may go, or 0 when it may go now.
pub fn remaining(last_sent: Option<u64>, limit_ms: u64, margin_ms: u64, now: u64) -> u64 {
   last_sent.map_or(0, |last| (last + limit_ms + margin_ms).saturating_sub(now))
}

/// "4.2s" under ten seconds, "37s" above.
pub fn short(ms: u64) -> String {
   if ms >= 10_000 {
      format!("{}s", ms.div_ceil(1000))
   } else {
      format!("{:.1}s", ms as f64 / 1000.0)
   }
}

/// One held message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
   pub id:      u32,
   pub channel: u64,
   pub text:    String,
}

/// Messages waiting for their channel's slowmode to end, oldest first.
#[derive(Default)]
pub struct Queue {
   pub held: Vec<Held>,
   next:     u32,
}

impl Queue {
   /// Holds `text` for `channel`, or gives `None` when that channel already holds `max`.
   pub fn push(&mut self, channel: u64, text: String, max: usize) -> Option<u32> {
      if self.count(channel) >= max {
         return None;
      }
      self.next += 1;
      self.held.push(Held { id: self.next, channel, text });
      Some(self.next)
   }

   pub fn count(&self, channel: u64) -> usize {
      self.held.iter().filter(|held| held.channel == channel).count()
   }

   pub fn first(&self, channel: u64) -> Option<&Held> {
      self.held.iter().find(|held| held.channel == channel)
   }

   pub fn remove(&mut self, id: u32) -> Option<Held> {
      let at = self.held.iter().position(|held| held.id == id)?;
      Some(self.held.remove(at))
   }

   pub fn clear(&mut self, channel: Option<u64>) {
      self.held.retain(|held| channel.is_some_and(|channel| held.channel != channel));
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn bypass_rules() {
      let ow = |id, member, allow, deny| Overwrite { id, member, allow, deny };
      assert!(bypasses(true, 0, 1, 2, &[], &[]));
      assert!(bypasses(false, ADMINISTRATOR, 1, 2, &[], &[]));
      assert!(!bypasses(false, 0, 1, 2, &[], &[]));
      assert!(bypasses(false, MANAGE_MESSAGES, 1, 2, &[], &[]));
      assert!(!bypasses(false, MANAGE_MESSAGES, 1, 2, &[], &[ow(1, false, 0, MANAGE_MESSAGES)]));
      assert!(bypasses(false, 0, 1, 2, &[5], &[ow(5, false, MANAGE_CHANNELS, 0)]));
      assert!(!bypasses(false, 0, 1, 2, &[6], &[ow(5, false, MANAGE_CHANNELS, 0)]));
      assert!(bypasses(false, 0, 1, 2, &[], &[ow(2, true, BYPASS_SLOWMODE, 0)]));
   }

   #[test]
   fn queue_and_time() {
      assert_eq!(remaining(None, 5000, 120, 10), 0);
      assert_eq!(remaining(Some(1000), 5000, 100, 2000), 4100);
      assert_eq!(remaining(Some(1000), 5000, 100, 9000), 0);
      assert_eq!(short(4100), "4.1s");
      assert_eq!(short(36_200), "37s");
      let mut queue = Queue::default();
      assert_eq!(queue.push(7, "a".into(), 2), Some(1));
      assert_eq!(queue.push(7, "b".into(), 2), Some(2));
      assert_eq!(queue.push(7, "c".into(), 2), None);
      assert_eq!(queue.push(8, "d".into(), 2), Some(3));
      assert_eq!(queue.first(7).map(|held| held.text.as_str()), Some("a"));
      assert_eq!(queue.remove(1).map(|held| held.text), Some("a".to_owned()));
      queue.clear(Some(7));
      assert_eq!((queue.count(7), queue.count(8)), (0, 1));
      queue.clear(None);
      assert!(queue.held.is_empty());
   }
}
