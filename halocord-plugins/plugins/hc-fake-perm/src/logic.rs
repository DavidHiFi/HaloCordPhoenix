//! The original's fixed lists: ban reasons, how much history a ban deletes, and timeout lengths.

pub const BAN_REASONS: [&str; 4] =
   ["Suspicious account or spam", "Compromised or hacked account", "Non-respect of server rules", "Other"];

pub const DELETE_OPTIONS: [&str; 4] = ["Don't delete anything", "Last hour", "Last 24 hours", "Last 7 days"];

/// The original selects "Last hour" at first.
pub const DELETE_DEFAULT: usize = 1;

pub const TIMEOUTS: [&str; 6] = ["60 sec", "5 min", "10 min", "1 hour", "1 day", "1 week"];

/// The toast after Change Nickname: the new name, or "(reset)" when it was cleared.
#[must_use]
pub fn renamed(nick: &str) -> String {
   let nick = nick.trim();
   format!("Nickname changed → {}", if nick.is_empty() { "(reset)" } else { nick })
}

/// Keeps at most the 32 letters the original's nickname box allows.
#[must_use]
pub fn clip_nick(nick: &str) -> String {
   nick.trim().chars().take(32).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn renamed_says_reset_when_empty() {
      assert_eq!(renamed("  "), "Nickname changed → (reset)");
      assert_eq!(renamed(" Bob "), "Nickname changed → Bob");
   }

   #[test]
   fn nick_is_clipped_to_32() {
      assert_eq!(clip_nick(&"x".repeat(40)).chars().count(), 32);
      assert_eq!(clip_nick(" ab "), "ab");
   }

   #[test]
   fn lists_match_the_original() {
      assert_eq!(BAN_REASONS[3], "Other");
      assert_eq!(DELETE_OPTIONS[DELETE_DEFAULT], "Last hour");
      assert_eq!(TIMEOUTS[5], "1 week");
   }
}
