//! A Deck key can outlive the JavaScript that pressed it. Keep the release in
//! this client and send it only to the account that accepted the press.
//! No hot-path timer or worker is needed when a key is not held.
use std::{
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use crate::{
   account::FrontAccount,
   discord::{
      self,
      DiscordError,
   },
   wasm::deck_voice,
};

pub(super) const COMMAND: &str = "set_ptt_active";

fn refused(message: &str) -> DiscordError {
   DiscordError::Command {
      name:    COMMAND.to_owned(),
      message: message.to_owned(),
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
   Active,
   Value,
}

impl Key {
   fn parse(args: &str) -> Option<(Self, bool)> {
      let args: serde_json::Value = serde_json::from_str(args).ok()?;
      let object = args.as_object()?;
      if object.len() != 1 {
         return None;
      }
      match (object.get("active"), object.get("value")) {
         (Some(a), None) => Some((Self::Active, a.as_bool()?)),
         (None, Some(v)) => Some((Self::Value, v.as_bool()?)),
         _ => None,
      }
   }

   fn args(self, down: bool) -> &'static str {
      match (self, down) {
         (Self::Active, true) => r#"{"active":true}"#,
         (Self::Value, true) => r#"{"value":true}"#,
         (Self::Active, false) => r#"{"active":false}"#,
         (Self::Value, false) => r#"{"value":false}"#,
      }
   }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Press {
   account:    u64,
   key:        Key,
   generation: u64,
}

impl Press {
   fn send(self, down: bool) -> Result<String, DiscordError> {
      discord::with_command_deadline(Instant::now() + Duration::from_secs(3), || {
         discord::command_as(&self.account.to_string(), COMMAND, self.key.args(down))
      })
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
   Starting,
   Held,
   Stopping,
   Retry,
}

// Only a rejection before dispatch permits trying another argument name.
// Timeouts and unreadable replies may still have started transmission.
fn rejected(error: &DiscordError) -> bool {
   match error {
      DiscordError::NoCommands | DiscordError::Unsupported | DiscordError::NotStarted => true,
      DiscordError::Command { name, message } if name == COMMAND => {
         let message = message.trim_start();
         [
            "unknown field ",
            "unknown variant ",
            "missing field ",
            "unknown command ",
            "invalid type:",
         ]
         .iter()
         .any(|prefix| message.starts_with(prefix))
      },
      _ => false,
   }
}

#[derive(Default)]
struct Gate {
   generation: u64,
   press:      Option<(Press, Phase)>,
}

impl Gate {
   fn start(&mut self, press: Press) -> bool {
      if self.generation != press.generation || self.press.is_some() {
         return false;
      }
      self.press = Some((press, Phase::Starting));
      true
   }

   // While starting, only the thread that issued the down can run the up.
   // Issuing it here could let a late down win after the plugin was removed.
   fn retire(&mut self) -> Option<Press> {
      self.generation = self.generation.wrapping_add(1);
      self.stop()
   }

   fn acknowledge(&mut self, press: Press, result: &Result<String, DiscordError>) -> Option<Press> {
      if self.press == Some((press, Phase::Starting)) && result.as_ref().is_err_and(rejected) {
         self.press = None;
         return None;
      }
      self.started(press, result.is_ok())
   }

   fn started(&mut self, press: Press, ok: bool) -> Option<Press> {
      if self.press != Some((press, Phase::Starting)) {
         return None;
      }
      self.press = Some((press, Phase::Held));
      if ok && press.generation == self.generation {
         None
      } else {
         self.stop()
      }
   }

   fn stop(&mut self) -> Option<Press> {
      let (press, Phase::Held | Phase::Retry) = self.press? else {
         return None;
      };
      self.press = Some((press, Phase::Stopping));
      Some(press)
   }

   fn stopped(&mut self, press: Press, ok: bool) {
      if self.press == Some((press, Phase::Stopping)) {
         self.press = (!ok).then_some((press, Phase::Retry));
      }
   }

   // A plugin can disappear while its release is in flight. If retirement
   // runs first, the JS callback that normally retries will never run.
   fn released_by_plugin(&mut self, press: Press, ok: bool) -> Option<Press> {
      if self.press != Some((press, Phase::Stopping)) {
         return None;
      }
      self.stopped(press, ok);
      if !ok && self.generation != press.generation {
         return self.stop();
      }
      None
   }
}

static GATE: Mutex<Gate> = Mutex::new(Gate {
   generation: 0,
   press:      None,
});

fn gate() -> MutexGuard<'static, Gate> {
   GATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn front() -> Option<u64> {
   match crate::platform()?.front_account() {
      FrontAccount::User(user) => Some(user),
      _ => None,
   }
}

fn guard() -> Option<u64> {
   let state = deck_voice::read();
   (matches!(state.status, "ready" | "off") && !state.cut_mic).then_some(state.guard)
}

pub(super) struct Request {
   generation: u64,
   key:        Key,
   down:       bool,
   owner:      Option<(u64, u64)>,
}

impl Request {
   pub(super) fn new(args: &str) -> Option<Self> {
      let (key, down) = Key::parse(args)?;
      let generation = gate().generation;
      let owner = if down { front().zip(guard()) } else { None };
      Some(Self {
         generation,
         key,
         down,
         owner,
      })
   }

   pub(super) fn run(self) -> Result<String, DiscordError> {
      // A new key-down never doubles as a successful retry. First drain the
      // previous request, and require another press after it has cleared.
      if !self.down {
         let press = {
            let mut state = gate();
            if state.generation != self.generation || state.press.is_none() {
               return Ok("null".into());
            }
            state
               .stop()
               .ok_or_else(|| refused("Push to Talk is still changing"))?
         };
         return release(press);
      }

      let Some((account, stamp)) = self.owner else {
         return Err(refused("Check the active account and Cut Mic"));
      };
      if front() != Some(account) || guard() != Some(stamp) {
         return Err(refused("The active account or Cut Mic changed"));
      }
      let press = Press {
         account,
         key: self.key,
         generation: self.generation,
      };
      let retry = {
         let mut state = gate();
         if state.start(press) {
            None
         } else if matches!(state.press, Some((_, Phase::Retry))) {
            state.stop()
         } else {
            return Err(refused("A previous key is held or the account changed"));
         }
      };
      if let Some(old) = retry {
         recover(old);
         return Err(refused("Releasing the previous key"));
      }
      let result = press.send(true);
      let cleanup = gate().acknowledge(press, &result);
      if let Some(active) = cleanup {
         recover(active);
      }
      result
   }
}

fn release(press: Press) -> Result<String, DiscordError> {
   let result = press.send(false);
   let cleanup = gate().released_by_plugin(press, result.is_ok());
   if let Some(active) = cleanup {
      recover(active);
   }
   result
}

pub(super) fn retire() {
   let cleanup = gate().retire();
   if let Some(active) = cleanup {
      recover(active);
   }
}

fn recover(press: Press) {
   // At most one release in flight. A persistent failure keeps the key
   // reserved. The next up, down or unload will retry only the release.
   let worker = thread::Builder::new()
      .name("deck-ptt-up".into())
      .spawn(move || {
         for delay in [0, 150, 500, 1500] {
            if delay > 0 {
               thread::sleep(Duration::from_millis(delay));
            }
            if press.send(false).is_ok() {
               gate().stopped(press, true);
               return;
            }
         }
         gate().stopped(press, false);
         log::warn!("Deck couldn't confirm Push to Talk was released. Check the microphone.");
      });
   if worker.is_err() {
      gate().stopped(press, false);
      log::warn!("Deck couldn't start the Push to Talk release worker.");
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const FIRST: Press = Press {
      account:    21,
      key:        Key::Active,
      generation: 0,
   };
   const SECOND: Press = Press {
      account:    22,
      key:        Key::Value,
      generation: 1,
   };

   #[test]
   fn release_uses_the_accepted_shape_only() {
      for key in [Key::Active, Key::Value] {
         for down in [false, true] {
            assert_eq!(Key::parse(key.args(down)), Some((key, down)));
         }
      }
      for invalid in [
         r#"{"active":true,"value":false}"#,
         r#"{"value":1}"#,
         "null",
         "{}",
      ] {
         assert!(Key::parse(invalid).is_none());
      }
   }

   #[test]
   fn queued_key_cannot_start_after_retirement() {
      let mut state = Gate::default();
      assert!(state.retire().is_none());
      assert!(!state.start(FIRST));
      assert!(state.start(SECOND));
   }

   #[test]
   fn unload_before_or_after_the_ack_keeps_exactly_one_release() {
      for early in [false, true] {
         let mut state = Gate::default();
         assert!(state.start(FIRST));
         let cleanup = if early {
            assert!(state.retire().is_none());
            assert!(!state.start(SECOND));
            state.started(FIRST, true)
         } else {
            assert!(state.started(FIRST, true).is_none());
            state.retire()
         };
         assert_eq!(cleanup, Some(FIRST));
         assert!(state.stop().is_none());
         state.stopped(FIRST, false);
         assert!(!state.start(SECOND));
         assert_eq!(state.stop(), Some(FIRST));
         state.stopped(FIRST, true);
         assert!(state.start(SECOND));
         state.stopped(FIRST, true);
         assert_eq!(state.press, Some((SECOND, Phase::Starting)));
      }
   }

   #[test]
   fn schema_rejection_allows_a_different_shape_but_missing_confirmation_does_not() {
      let fallback = Press {
         key: Key::Value,
         ..FIRST
      };
      for reason in [
         "unknown field `active`",
         "missing field `value`",
         "unknown variant `set_ptt_active`",
      ] {
         let mut state = Gate::default();
         assert!(state.start(FIRST));
         assert_eq!(state.acknowledge(FIRST, &Err(refused(reason))), None);
         assert!(state.start(fallback));
         assert!(state.acknowledge(fallback, &Ok(String::new())).is_none());
         assert_eq!(state.stop(), Some(fallback));
      }
      for reason in [
         "no answer in the time a blocking hook allows",
         "the reply is not UTF-8",
         "device busy",
      ] {
         let mut state = Gate::default();
         assert!(state.start(FIRST));
         assert_eq!(state.acknowledge(FIRST, &Err(refused(reason))), Some(FIRST));
         assert!(!state.start(fallback));
      }
   }

   #[test]
   fn retirement_takes_over_a_failed_release_on_either_side_of_the_callback() {
      for before in [true, false] {
         let mut state = Gate::default();
         assert!(state.start(FIRST));
         assert!(state.started(FIRST, true).is_none());
         assert_eq!(state.stop(), Some(FIRST));
         let (first, next) = if before {
            (state.retire(), state.released_by_plugin(FIRST, false))
         } else {
            (state.released_by_plugin(FIRST, false), state.retire())
         };
         assert_eq!((first, next), (None, Some(FIRST)));
         assert!(!state.start(SECOND));
         assert!(state.stop().is_none());
         state.stopped(FIRST, true);
         assert!(state.start(SECOND));
      }
   }

   #[test]
   fn ambiguous_down_is_also_released() {
      let mut state = Gate::default();
      assert!(state.start(FIRST));
      assert_eq!(state.started(FIRST, false), Some(FIRST));
      assert!(state.retire().is_none());
      assert!(!state.start(SECOND));
      state.stopped(FIRST, true);
      assert!(state.start(SECOND));
   }
}
