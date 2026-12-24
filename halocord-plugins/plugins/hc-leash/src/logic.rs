//! When to move the leashed person. Kept free of the SDK so it tests on the host.

/// The voice channel to move the leashed person to: yours, when you just changed
/// channel and they are in a different one (or their channel is not known yet
/// because they are not in voice, which never moves anyone).
#[must_use]
pub fn move_to(mine_now: Option<u64>, mine_before: Option<u64>, theirs: Option<u64>) -> Option<u64> {
   let now = mine_now?;
   if Some(now) == mine_before {
      return None;
   }
   match theirs {
      Some(channel) if channel != now => Some(now),
      _ => None,
   }
}

/// The request body that moves a server member to `channel`.
#[must_use]
pub fn body(channel: u64) -> String {
   format!("{{\"channel_id\":\"{channel}\"}}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn moves_only_on_my_change() {
      assert_eq!(move_to(Some(2), Some(1), Some(9)), Some(2));
      assert_eq!(move_to(Some(2), Some(2), Some(9)), None);
      assert_eq!(move_to(None, Some(1), Some(9)), None);
      assert_eq!(move_to(Some(2), None, Some(9)), Some(2));
   }

   #[test]
   fn leaves_them_when_they_are_with_me_or_nowhere() {
      assert_eq!(move_to(Some(2), Some(1), Some(2)), None);
      assert_eq!(move_to(Some(2), Some(1), None), None);
   }

   #[test]
   fn body_names_the_channel() {
      assert_eq!(body(42), "{\"channel_id\":\"42\"}");
   }
}
