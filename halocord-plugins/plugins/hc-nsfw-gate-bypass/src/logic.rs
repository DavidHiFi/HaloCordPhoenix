//! The values NSFWGateBypass forces, kept apart from the host calls so they are tested.

/// Discord's `PARTNER` user flag (`1 << 1`), which the original sets on the signed-in user.
pub const PARTNER: u64 = 1 << 1;
/// Discord's `CERTIFIED_MODERATOR` user flag (`1 << 18`), which the original sets too.
pub const CERTIFIED_MODERATOR: u64 = 1 << 18;

/// The signed-in user's fields and the JSON each is forced to, as the original's
/// `applyMasterMask` defines them.
pub const USER_FIELDS: [(&str, &str); 7] = [
   ("date_of_birth", "\"1997-11-24\""),
   ("age_group", "1"),
   ("age_verification_status", "3"),
   ("age_gate_done", "true"),
   ("underage", "false"),
   ("nsfw_allowed", "true"),
   ("guild_nsfw_allowed", "true"),
];

/// The user's flags with the two the original adds.
#[must_use]
pub const fn masked_flags(flags: u64) -> u64 {
   flags | PARTNER | CERTIFIED_MODERATOR
}

/// Whether `user` is the signed-in account, by the id text Discord sends.
#[must_use]
pub fn is_me(user: Option<&str>, me: Option<u64>) -> bool {
   match (user.and_then(|id| id.parse::<u64>().ok()), me) {
      (Some(user), Some(me)) => user == me,
      _ => false,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn flags_add_partner_and_moderator_and_keep_the_rest() {
      assert_eq!(masked_flags(0), 2 | 262_144);
      assert_eq!(masked_flags(64), 64 | 2 | 262_144);
      assert_eq!(masked_flags(masked_flags(1)), masked_flags(1));
   }

   #[test]
   fn user_fields_parse_as_json_literals() {
      for (key, json) in USER_FIELDS {
         assert!(!key.is_empty());
         assert!(json == "true" || json == "false" || json.parse::<u8>().is_ok() || json.starts_with('"'));
      }
   }

   #[test]
   fn only_the_signed_in_id_matches() {
      assert!(is_me(Some("42"), Some(42)));
      assert!(!is_me(Some("43"), Some(42)));
      assert!(!is_me(None, Some(42)));
      assert!(!is_me(Some("42"), None));
      assert!(!is_me(Some("not an id"), Some(42)));
   }
}
