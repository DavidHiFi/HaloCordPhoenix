//! When an idle or crowded-out mic gets muted, by the rules of TestCord's AutoMute: after the
//! timeout with no speaking, or when someone you never shared the channel with unmuted joins it.
//! The decisions here are pure; the plugin polls Discord's voice state and asks them.

/// How often to look while you are in voice. Short, so a quick word still counts as speaking.
pub const IN_VOICE_MS: u32 = 500;
/// How often to look while you are not.
pub const OUT_OF_VOICE_MS: u32 = 1000;
/// The shortest inactivity timeout, seconds.
pub const LEAST_TIMEOUT: f64 = 15.0;
/// The longest inactivity timeout, seconds.
pub const MOST_TIMEOUT: f64 = 900.0;
/// What the original says when the timeout runs out.
pub const SILENT: &str = "You have been silent for a while, so your mic has been automatically muted.";

/// The timeout setting in milliseconds, clamped to the original's range.
#[must_use]
pub fn timeout_ms(seconds: f64) -> u64 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped positive")]
   let ms = (seconds.clamp(LEAST_TIMEOUT, MOST_TIMEOUT) * 1000.0) as u64;
   ms
}

/// What is known about the call you are in.
#[derive(Default)]
pub struct Watch {
   channel:   Option<u64>,
   muted:     bool,
   /// Everyone you were in the channel with while unmuted. Kept until you leave voice.
   trusted:   Vec<u64>,
   spoken_at: u64,
}

impl Watch {
   /// Counts `people` as known, so they never mute you.
   pub fn trust(&mut self, people: &[u64]) {
      for id in people {
         if !self.trusted.contains(id) {
            self.trusted.push(*id);
         }
      }
   }

   /// Starts the silence over.
   pub const fn restart(&mut self, now: u64) {
      self.spoken_at = now;
   }

   /// Takes in the call as it is now. Gives the people in it who are not known yet, or nobody
   /// while you are muted and on the look that sees you join, move or unmute.
   pub fn look(&mut self, channel: Option<u64>, muted: bool, people: &[u64], speaking: bool, now: u64) -> Vec<u64> {
      if channel.is_none() {
         *self = Self::default();
         return Vec::new();
      }
      if self.channel != channel || self.muted != muted {
         self.channel = channel;
         self.muted = muted;
         self.restart(now);
         if !muted {
            self.trust(people);
         }
         return Vec::new();
      }
      if speaking {
         self.restart(now);
      }
      if muted {
         return Vec::new();
      }
      people.iter().copied().filter(|id| !self.trusted.contains(id)).collect()
   }

   /// Whether you have been in voice, unmuted and silent for `timeout`.
   #[must_use]
   pub const fn idle(&self, now: u64, timeout: u64) -> bool {
      self.channel.is_some() && !self.muted && now >= self.spoken_at.saturating_add(timeout)
   }
}

/// The names as a sentence has them: "a", "a and b" or "a, b, and c".
#[must_use]
pub fn join(names: &[String]) -> String {
   match names {
      [] => String::new(),
      [one] => one.clone(),
      [one, two] => format!("{one} and {two}"),
      [most @ .., last] => format!("{}, and {last}", most.join(", ")),
   }
}

/// What the original says when `names` joined.
#[must_use]
pub fn joined(names: &[String]) -> String {
   format!(
      "{} who isn't your friend has joined your voice channel, so your mic has been automatically muted.",
      join(names)
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   const CALL: Option<u64> = Some(1);

   #[test]
   fn a_newcomer_is_a_stranger_until_you_unmute() {
      let mut watch = Watch::default();
      assert!(watch.look(CALL, false, &[7, 8], false, 0).is_empty());
      assert!(watch.look(CALL, false, &[7, 8], false, 1).is_empty());
      assert_eq!(watch.look(CALL, false, &[7, 8, 9], false, 2), [9]);
      // Muted by the plugin, then unmuted by you with 9 still there.
      assert!(watch.look(CALL, true, &[7, 8, 9], false, 3).is_empty());
      assert!(watch.look(CALL, true, &[7, 8, 9], false, 4).is_empty());
      assert!(watch.look(CALL, false, &[7, 8, 9], false, 5).is_empty());
      assert!(watch.look(CALL, false, &[7, 8, 9], false, 6).is_empty());
   }

   #[test]
   fn joining_muted_trusts_nobody() {
      let mut watch = Watch::default();
      watch.look(CALL, true, &[7], false, 0);
      assert!(watch.trusted.is_empty());
   }

   #[test]
   fn trust_lasts_until_you_leave_voice() {
      let mut watch = Watch::default();
      watch.look(CALL, false, &[7], false, 0);
      watch.look(Some(2), false, &[8], false, 1);
      assert!(watch.look(Some(2), false, &[7, 8], false, 2).is_empty());
      watch.look(None, false, &[], false, 3);
      watch.look(CALL, false, &[8], false, 4);
      assert_eq!(watch.look(CALL, false, &[7, 8], false, 5), [7]);
   }

   #[test]
   fn silence_counts_from_the_last_word_join_or_unmute() {
      let mut watch = Watch::default();
      assert!(!watch.idle(1_000_000, 15_000));
      watch.look(CALL, false, &[], false, 1_000);
      assert!(!watch.idle(15_999, 15_000));
      assert!(watch.idle(16_000, 15_000));
      watch.look(CALL, false, &[], true, 10_000);
      assert!(!watch.idle(16_000, 15_000));
      watch.look(CALL, true, &[], false, 20_000);
      assert!(!watch.idle(90_000, 15_000));
      watch.look(CALL, false, &[], false, 90_000);
      assert!(!watch.idle(90_001, 15_000));
      assert!(watch.idle(105_000, 15_000));
   }

   #[test]
   fn names_read_as_a_sentence() {
      let names = ["a", "b", "c"].map(str::to_owned);
      assert_eq!(join(&names[..1]), "a");
      assert_eq!(join(&names[..2]), "a and b");
      assert_eq!(join(&names), "a, b, and c");
   }

   #[test]
   fn timeouts() {
      assert_eq!(timeout_ms(300.0), 300_000);
      assert_eq!(timeout_ms(1.0), 15_000);
      assert_eq!(timeout_ms(9999.0), 900_000);
   }
}
