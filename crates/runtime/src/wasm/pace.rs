//! Holds back the redraws of a plugin whose decorations take too long to
//! draw, so one slow plugin can't keep the drawing worker and Discord busy.
//! What it draws stays on screen meanwhile, and new items are still drawn.

use std::{
   sync::Mutex,
   time::{
      Duration,
      Instant,
   },
};

use crate::wasm::lock;

/// Drawing for [`TOO_LONG`] within [`WINDOW`] holds a plugin back.
const WINDOW: Duration = Duration::from_secs(10);
const TOO_LONG: Duration = Duration::from_secs(2);
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const LONGEST_PAUSE: Duration = Duration::from_mins(1);

#[derive(Default)]
pub struct Pace(Mutex<State>);

#[derive(Default)]
struct State {
   window: Option<Instant>,
   spent:  Duration,
   pause:  Duration,
   until:  Option<Instant>,
   /// Decorators that asked for a redraw during the pause.
   held:   Vec<u64>,
}

impl Pace {
   /// Counts a draw that took `took`. `Some` when it starts a pause, whose
   /// end the caller reports through [`Pace::resume`].
   pub fn drew(&self, took: Duration, now: Instant) -> Option<Duration> {
      let mut state = lock(&self.0);
      if state.until.is_some_and(|until| now < until) {
         return None;
      }
      if state
         .window
         .is_none_or(|window| now.duration_since(window) >= WINDOW)
      {
         state.window = Some(now);
         state.spent = Duration::ZERO;
      }
      state.spent += took;
      if state.spent < TOO_LONG {
         return None;
      }
      // Slow again soon after the last pause: wait longer this time.
      let again = state
         .until
         .is_some_and(|until| now.duration_since(until) < LONGEST_PAUSE);
      state.pause = if again {
         (state.pause * 2).min(LONGEST_PAUSE)
      } else {
         FIRST_PAUSE
      };
      state.until = Some(now + state.pause);
      state.window = None;
      Some(state.pause)
   }

   /// Whether `decorator`'s redraw waits for the pause to end.
   pub fn holds(&self, decorator: u64, now: Instant) -> bool {
      let mut state = lock(&self.0);
      let paused = state.until.is_some_and(|until| now < until);
      if paused && !state.held.contains(&decorator) {
         state.held.push(decorator);
      }
      paused
   }

   /// The decorators whose redraws the pause held.
   pub fn resume(&self) -> Vec<u64> {
      std::mem::take(&mut lock(&self.0).held)
   }
}

#[cfg(test)]
mod tests {
   use std::time::{
      Duration,
      Instant,
   };

   use super::{
      FIRST_PAUSE,
      LONGEST_PAUSE,
      Pace,
   };

   const SECOND: Duration = Duration::from_secs(1);

   #[test]
   fn quick_plugins_are_never_held() {
      let (pace, start) = (Pace::default(), Instant::now());
      for tick in 0..100 {
         let now = start + SECOND * tick;
         assert_eq!(pace.drew(SECOND / 10, now), None);
         assert!(!pace.holds(1, now));
      }
   }

   #[test]
   fn a_slow_plugin_waits_and_then_catches_up() {
      let (pace, start) = (Pace::default(), Instant::now());
      assert_eq!(pace.drew(SECOND, start), None);
      assert_eq!(pace.drew(SECOND, start), Some(FIRST_PAUSE));
      assert!(pace.holds(7, start));
      assert!(pace.holds(7, start + SECOND));
      assert_eq!(pace.drew(SECOND * 3, start + SECOND), None);
      assert_eq!(pace.resume(), [7]);
      assert!(!pace.holds(7, start + FIRST_PAUSE));
      assert!(pace.resume().is_empty());
   }

   #[test]
   fn pauses_grow_while_it_stays_slow() {
      let (pace, mut now) = (Pace::default(), Instant::now());
      let pauses = [5, 10, 20, 40, 60, 60].map(Duration::from_secs);
      for pause in pauses {
         assert_eq!(pace.drew(SECOND * 2, now), Some(pause));
         now += pause;
      }
      now += LONGEST_PAUSE;
      assert_eq!(pace.drew(SECOND * 2, now), Some(FIRST_PAUSE));
   }
}
