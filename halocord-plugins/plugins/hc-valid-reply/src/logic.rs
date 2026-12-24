//! Plain pieces of Valid Reply: which reply fetches may run, and when the same
//! one may be tried again. Times are milliseconds since the epoch, passed in
//! so the rules test without a clock.

use std::collections::{
   HashMap,
   HashSet,
};

/// How long a failed fetch waits before it may be tried again.
pub const RETRY_MS: u64 = 5_000;
/// Most failed fetches remembered at once; older entries go first.
pub const RETRY_KEPT: usize = 500;
/// Most previews one loaded page fills in, so a history page stays quick.
pub const PAGE_FETCHES: usize = 10;

#[derive(Default)]
pub struct FetchGuard {
   in_flight:  HashSet<String>,
   retry_at:   HashMap<String, u64>,
   retry_order: Vec<String>,
}

impl FetchGuard {
   /// Starts a fetch for `key` when none is running and its last failure has
   /// cooled down. True when the caller owns the fetch now.
   pub fn begin(&mut self, key: &str, now: u64) -> bool {
      if self.in_flight.contains(key) {
         return false;
      }
      if let Some(until) = self.retry_at.get(key) {
         if now < *until {
            return false;
         }
         self.retry_at.remove(key);
         self.retry_order.retain(|kept| kept != key);
      }
      self.in_flight.insert(key.to_owned());
      true
   }

   /// Ends the fetch for `key`. A failure waits [`RETRY_MS`] before the next
   /// try; a success forgets the failure.
   pub fn finish(&mut self, key: &str, now: u64, ok: bool) {
      self.in_flight.remove(key);
      if ok {
         self.retry_at.remove(key);
         self.retry_order.retain(|kept| kept != key);
         return;
      }
      if !self.retry_at.contains_key(key) {
         self.retry_order.push(key.to_owned());
      }
      self.retry_at.insert(key.to_owned(), now.saturating_add(RETRY_MS));
      while self.retry_order.len() > RETRY_KEPT {
         let oldest = self.retry_order.remove(0);
         self.retry_at.remove(&oldest);
      }
   }

}

/// The key one referenced message is fetched under.
#[must_use]
pub fn fetch_key(channel: u64, message: u64) -> String {
   format!("{channel}:{message}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn runs_once_at_a_time() {
      let mut guard = FetchGuard::default();
      assert!(guard.begin("1:2", 100));
      assert!(!guard.begin("1:2", 100));
      guard.finish("1:2", 100, true);
      assert!(guard.begin("1:2", 100));
   }

   #[test]
   fn failed_fetch_waits_before_retry() {
      let mut guard = FetchGuard::default();
      assert!(guard.begin("1:2", 0));
      guard.finish("1:2", 0, false);
      assert!(!guard.begin("1:2", RETRY_MS - 1));
      assert!(guard.begin("1:2", RETRY_MS));
      guard.finish("1:2", RETRY_MS, true);
      assert!(guard.begin("1:2", RETRY_MS));
   }

   #[test]
   fn failure_memory_is_capped() {
      let mut guard = FetchGuard::default();
      for n in 0..(RETRY_KEPT as u64 + 10) {
         let key = fetch_key(1, n);
         assert!(guard.begin(&key, 0));
         guard.finish(&key, 0, false);
      }
      // The oldest failures were forgotten, so those may run again at once.
      assert!(guard.begin(&fetch_key(1, 0), 1));
      assert!(!guard.begin(&fetch_key(1, RETRY_KEPT as u64 + 9), 1));
   }

   #[test]
   fn keys_name_the_channel_and_message() {
      assert_eq!(fetch_key(42, 7), "42:7");
   }
}
