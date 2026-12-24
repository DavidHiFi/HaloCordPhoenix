//! Who to move when the person who follows you is not where you are.

/// The user ID saved in the setting, if it holds one.
#[must_use]
pub fn target(text: &str) -> Option<u64> {
   text.trim().parse().ok().filter(|id| *id > 0)
}

/// The seat to move them to: yours, when you are both in voice in the same
/// server and in different channels. `mine` and `theirs` are (server, channel).
#[must_use]
pub fn move_to(mine: Option<(u64, u64)>, theirs: Option<(u64, u64)>) -> Option<(u64, u64)> {
   match (mine, theirs) {
      (Some((guild, channel)), Some((other, _))) if guild == other => Some((guild, channel)),
      _ => None,
   }
   .filter(|(_, channel)| theirs.is_some_and(|(_, there)| there != *channel))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_setting() {
      assert_eq!(target(" 123 "), Some(123));
      assert_eq!(target(""), None);
      assert_eq!(target("0"), None);
      assert_eq!(target("abc"), None);
   }

   #[test]
   fn moves_only_across_channels_in_one_server() {
      assert_eq!(move_to(Some((1, 10)), Some((1, 11))), Some((1, 10)));
      assert_eq!(move_to(Some((1, 10)), Some((1, 10))), None);
      assert_eq!(move_to(Some((1, 10)), Some((2, 11))), None);
      assert_eq!(move_to(None, Some((1, 11))), None);
      assert_eq!(move_to(Some((1, 10)), None), None);
   }
}
