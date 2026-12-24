/// How long after a move the guard waits before acting again, in milliseconds.
pub const DEBOUNCE_MS: u64 = 3_000;

/// What the guard should do about your own voice state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
   /// Join this channel again.
   Rejoin(u64),
   /// Go back to this pinned channel.
   MoveBack(u64),
   /// Turn the server mute off in this server.
   Unmute(u64),
   /// Turn the server deafen off in this server.
   Undeafen(u64),
}

/// The switches that decide what the guard may do.
#[derive(Clone, Copy)]
pub struct Rules {
   pub reconnect:    bool,
   pub auto_unmute:  bool,
   pub auto_undeafen: bool,
   pub move_to_pinned: bool,
}

/// Your own voice state as one event reported it.
#[derive(Clone, Copy)]
pub struct Mine {
   pub guild:        Option<u64>,
   pub channel:      Option<u64>,
   pub server_mute:  bool,
   pub server_deaf:  bool,
}

#[derive(Default)]
pub struct Guard {
   last_channel:    Option<u64>,
   pinned:          Option<u64>,
   last_move_ms:    u64,
   cooldown_to_ms:  u64,
}

impl Guard {
   pub const fn new() -> Self {
      Self { last_channel: None, pinned: None, last_move_ms: 0, cooldown_to_ms: 0 }
   }

   #[must_use]
   pub fn pinned(&self) -> Option<u64> {
      self.pinned
   }

   /// Pin a channel, or unpin it when it is already pinned.
   pub fn toggle_pin(&mut self, channel: u64) {
      self.pinned = if self.pinned == Some(channel) { None } else { Some(channel) };
   }

   fn cool(&mut self, now_ms: u64, cooldown_ms: u64) {
      self.last_move_ms = now_ms;
      self.cooldown_to_ms = now_ms.saturating_add(cooldown_ms);
   }

   /// Decide what to do for one of your own voice events at `now_ms`.
   pub fn on_mine(&mut self, event: Mine, rules: Rules, now_ms: u64, cooldown_ms: u64) -> Vec<Action> {
      if now_ms < self.cooldown_to_ms {
         return Vec::new();
      }
      let Some(channel) = event.channel else {
         // You left voice. Only a pin to the channel you were in brings you back.
         if rules.reconnect
            && self.pinned.is_some()
            && self.pinned == self.last_channel
            && now_ms.saturating_sub(self.last_move_ms) > DEBOUNCE_MS
            && let Some(back) = self.last_channel
         {
            self.cool(now_ms, cooldown_ms);
            return vec![Action::Rejoin(back)];
         }
         return Vec::new();
      };
      self.last_channel = Some(channel);
      self.last_move_ms = now_ms;
      if rules.move_to_pinned && let Some(pinned) = self.pinned.filter(|pinned| *pinned != channel) {
         self.cool(now_ms, cooldown_ms);
         return vec![Action::MoveBack(pinned)];
      }
      let mut acts = Vec::new();
      if rules.auto_undeafen && event.server_deaf && let Some(guild) = event.guild {
         acts.push(Action::Undeafen(guild));
      }
      if rules.auto_unmute && event.server_mute && let Some(guild) = event.guild {
         acts.push(Action::Unmute(guild));
      }
      if !acts.is_empty() {
         self.cool(now_ms, cooldown_ms);
      }
      acts
   }
}

/// A cooldown in seconds, clamped so a stray setting cannot freeze the guard.
#[must_use]
pub fn cooldown_ms(seconds: f64) -> u64 {
   if seconds.is_finite() && seconds > 0.0 {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let ms = (seconds.min(60.0) * 1000.0) as u64;
      ms
   } else {
      0
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Action,
      Guard,
      Mine,
      Rules,
      cooldown_ms,
   };

   fn rules() -> Rules {
      Rules { reconnect: true, auto_unmute: true, auto_undeafen: true, move_to_pinned: true }
   }

   fn mine(channel: Option<u64>) -> Mine {
      Mine { guild: Some(5), channel, server_mute: false, server_deaf: false }
   }

   #[test]
   fn reconnects_to_pinned_after_drop() {
      let mut guard = Guard::default();
      guard.toggle_pin(9);
      assert_eq!(guard.on_mine(mine(Some(9)), rules(), 10_000, 2_000), vec![]);
      assert_eq!(guard.on_mine(mine(None), rules(), 20_000, 2_000), [Action::Rejoin(9)]);
   }

   #[test]
   fn no_pin_no_reconnect() {
      let mut guard = Guard::default();
      guard.on_mine(mine(Some(9)), rules(), 10_000, 0);
      assert!(guard.on_mine(mine(None), rules(), 20_000, 0).is_empty());
   }

   #[test]
   fn move_back_to_pin() {
      let mut guard = Guard::default();
      guard.toggle_pin(9);
      assert_eq!(guard.on_mine(mine(Some(4)), rules(), 10_000, 0), [Action::MoveBack(9)]);
   }

   #[test]
   fn unmutes_and_undeafens() {
      let mut guard = Guard::default();
      let event = Mine { guild: Some(5), channel: Some(9), server_mute: true, server_deaf: true };
      assert_eq!(guard.on_mine(event, rules(), 10_000, 0), [Action::Undeafen(5), Action::Unmute(5)]);
   }

   #[test]
   fn cooldown_blocks_repeat_actions() {
      let mut guard = Guard::default();
      let event = Mine { guild: Some(5), channel: Some(9), server_mute: true, server_deaf: false };
      assert_eq!(guard.on_mine(event, rules(), 10_000, 5_000), [Action::Unmute(5)]);
      assert!(guard.on_mine(event, rules(), 12_000, 5_000).is_empty());
      assert_eq!(guard.on_mine(event, rules(), 16_000, 5_000), [Action::Unmute(5)]);
   }

   #[test]
   fn toggling_pin_twice_clears_it() {
      let mut guard = Guard::default();
      guard.toggle_pin(9);
      assert_eq!(guard.pinned(), Some(9));
      guard.toggle_pin(9);
      assert_eq!(guard.pinned(), None);
   }

   #[test]
   fn cooldown_clamps() {
      assert_eq!(cooldown_ms(2.0), 2_000);
      assert_eq!(cooldown_ms(0.0), 0);
      assert_eq!(cooldown_ms(f64::NAN), 0);
   }
}
