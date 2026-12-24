//! Pure parts of AutoDeco, tested on the host.

/// Whether the picked person just joined the channel you are in: they sit in
/// your channel now, and were not there before this change.
#[must_use]
pub fn should_disconnect(target_now: Option<u64>, target_before: Option<u64>, mine: Option<u64>) -> bool {
   matches!((target_now, mine), (Some(now), Some(mine)) if now == mine)
      && target_before != target_now
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn disconnects_when_they_join_you() {
      assert!(should_disconnect(Some(10), None, Some(10)));
      assert!(should_disconnect(Some(10), Some(11), Some(10)));
   }

   #[test]
   fn stays_otherwise() {
      assert!(!should_disconnect(Some(10), Some(10), Some(10)), "already there");
      assert!(!should_disconnect(Some(11), None, Some(10)), "other channel");
      assert!(!should_disconnect(None, Some(10), Some(10)), "left");
      assert!(!should_disconnect(Some(10), None, None), "you are not in voice");
   }
}
