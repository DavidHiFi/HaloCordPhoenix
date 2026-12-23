//! Cheap running totals for `GET /status`: what each wasm plugin costs, and how
//! often Sunbird makes Discord redraw. Relaxed atomics only, so counting costs
//! nothing worth counting.

use std::{
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::Duration,
};

use serde::Serialize;

#[derive(Default)]
pub struct Counter(AtomicU64);

impl Counter {
   const fn new() -> Self {
      Self(AtomicU64::new(0))
   }

   pub fn add(&self, count: u64) {
      self.0.fetch_add(count, Ordering::Relaxed);
   }

   #[must_use]
   pub fn get(&self) -> u64 {
      self.0.load(Ordering::Relaxed)
   }

   fn raise(&self, to: u64) {
      self.0.fetch_max(to, Ordering::Relaxed);
   }
}

/// Redraws Sunbird asked Discord for since it started.
pub struct Redraws {
   /// Every view of every window, the costly kind.
   pub window:     Counter,
   /// Only the views that show what changed.
   pub targeted:   Counter,
   /// Skipped, since nothing on screen shows what changed.
   pub off_screen: Counter,
}

pub static REDRAWS: Redraws = Redraws {
   window:     Counter::new(),
   targeted:   Counter::new(),
   off_screen: Counter::new(),
};

/// Calls into a plugin and the wall time they took.
#[derive(Default)]
pub struct Timed {
   calls:   Counter,
   nanos:   Counter,
   longest: Counter,
}

impl Timed {
   pub fn add(&self, took: Duration) {
      let nanos = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
      self.calls.add(1);
      self.nanos.add(nanos);
      self.longest.raise(nanos);
   }

   fn totals(&self) -> Total {
      Total {
         calls:  self.calls.get(),
         ms:     self.nanos.get() / 1_000_000,
         max_us: self.longest.get() / 1_000,
      }
   }
}

/// What one wasm plugin has cost since it loaded, restarts included.
#[derive(Default)]
pub struct Usage {
   /// Hooks that held the thread calling them, often Discord's main one.
   pub hooks:          Timed,
   /// Steps of its async work, on the thread every plugin shares.
   pub steps:          Timed,
   /// Hooks skipped because the plugin was busy.
   pub skipped:        Counter,
   /// Decorations it asked to have drawn again.
   pub invalidated:    Counter,
   /// Times its storage file was written.
   pub storage_writes: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Total {
   pub calls:  u64,
   pub ms:     u64,
   pub max_us: u64,
}

/// [`Usage`] as `/status` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct UsageTotals {
   pub hooks:          Total,
   pub steps:          Total,
   pub skipped:        u64,
   pub invalidated:    u64,
   pub storage_writes: u64,
}

impl Usage {
   #[must_use]
   pub fn totals(&self) -> UsageTotals {
      UsageTotals {
         hooks:          self.hooks.totals(),
         steps:          self.steps.totals(),
         skipped:        self.skipped.get(),
         invalidated:    self.invalidated.get(),
         storage_writes: self.storage_writes.get(),
      }
   }
}

/// [`Redraws`] as `/status` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RedrawTotals {
   pub window:     u64,
   pub targeted:   u64,
   pub off_screen: u64,
}

impl Redraws {
   #[must_use]
   pub fn totals(&self) -> RedrawTotals {
      RedrawTotals {
         window:     self.window.get(),
         targeted:   self.targeted.get(),
         off_screen: self.off_screen.get(),
      }
   }
}

#[cfg(test)]
mod tests {
   use std::time::Duration;

   use super::{
      Total,
      Usage,
   };

   #[test]
   fn totals_sum_the_time_and_keep_the_longest_call() {
      let usage = Usage::default();
      usage.hooks.add(Duration::from_micros(1500));
      usage.hooks.add(Duration::from_micros(700));
      assert_eq!(
         usage.totals().hooks,
         Total {
            calls:  2,
            ms:     2,
            max_us: 1500,
         }
      );
      assert_eq!(usage.totals().steps.calls, 0);
   }
}
