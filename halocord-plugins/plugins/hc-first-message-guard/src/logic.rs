//! Holds back the first message in a channel until it is sent a second time.

/// What the guard remembers between sends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard {
   /// The channel the last message went out in.
   pub confirmed: Option<u64>,
   /// The held message: its channel, its text and when it was held (ms).
   pub held:      Option<(u64, String, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
   /// Let the message go.
   Send,
   /// Hold it back and ask for a second send.
   Hold,
}

impl Guard {
   /// Decides one send in `channel` at `now` ms. The next send in the same channel within
   /// `window` ms confirms it, where a `window` of 0 never runs out. With `same_text` on it
   /// must be the same text, ignoring spaces at the ends.
   pub fn decide(&mut self, channel: u64, text: &str, same_text: bool, now: u64, window: u64) -> Step {
      if self.confirmed == Some(channel) {
         self.held = None;
         return Step::Send;
      }
      if let Some((held_channel, held_text, at)) = &self.held
         && *held_channel == channel
         && (window == 0 || now.saturating_sub(*at) <= window)
         && (!same_text || held_text.trim() == text.trim())
      {
         self.held = None;
         self.confirmed = Some(channel);
         return Step::Send;
      }
      self.confirmed = None;
      self.held = Some((channel, text.to_owned(), now));
      Step::Hold
   }

   /// Forgets every channel, as on a restart.
   pub fn reset(&mut self) {
      *self = Self::default();
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn first_send_is_held_then_second_goes() {
      let mut guard = Guard::default();
      assert_eq!(guard.decide(1, "hi", true, 0, 0), Step::Hold);
      assert_eq!(guard.decide(1, "hi ", true, 0, 0), Step::Send);
      assert_eq!(guard.decide(1, "next", true, 0, 0), Step::Send);
   }

   #[test]
   fn new_channel_asks_again() {
      let mut guard = Guard::default();
      guard.decide(1, "a", true, 0, 0);
      guard.decide(1, "a", true, 0, 0);
      assert_eq!(guard.decide(2, "b", true, 0, 0), Step::Hold);
      assert_eq!(guard.decide(1, "c", true, 0, 0), Step::Hold);
   }

   #[test]
   fn changed_text_holds_again() {
      let mut guard = Guard::default();
      guard.decide(1, "a", true, 0, 0);
      assert_eq!(guard.decide(1, "b", true, 0, 0), Step::Hold);
      assert_eq!(guard.decide(1, "b", true, 0, 0), Step::Send);
   }

   #[test]
   fn any_text_confirms_when_same_text_is_off() {
      let mut guard = Guard::default();
      guard.decide(1, "a", false, 0, 0);
      assert_eq!(guard.decide(1, "c", false, 0, 0), Step::Send);
   }

   #[test]
   fn stale_hold_asks_again() {
      let mut guard = Guard::default();
      guard.decide(1, "a", true, 0, 1_000);
      assert_eq!(guard.decide(1, "a", true, 5_000, 1_000), Step::Hold);
      assert_eq!(guard.decide(1, "a", true, 5_500, 1_000), Step::Send);
   }

   #[test]
   fn reset_forgets() {
      let mut guard = Guard::default();
      guard.decide(1, "a", true, 0, 0);
      guard.decide(1, "a", true, 0, 0);
      guard.reset();
      assert_eq!(guard.decide(1, "a", true, 0, 0), Step::Hold);
   }
}
