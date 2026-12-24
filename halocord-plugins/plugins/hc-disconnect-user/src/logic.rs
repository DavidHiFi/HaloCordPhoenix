//! Who to disconnect and whether you may, kept free of the SDK so it tests
//! on the host.

/// Discord's MOVE_MEMBERS permission bit.
const MOVE_MEMBERS: u64 = 1 << 24;

/// A saved user id as a person to watch, or none when the setting is empty.
#[must_use]
pub fn target(saved: &str) -> Option<u64> {
   saved.trim().parse().ok().filter(|id| *id != 0)
}

/// Whether a member permission string (a decimal bitfield) holds MOVE_MEMBERS.
#[must_use]
pub fn can_move(permissions: &str) -> bool {
   permissions.trim().parse::<u64>().is_ok_and(|bits| bits & MOVE_MEMBERS != 0)
}

/// Whether `user` just joined or moved voice channels (`old` to `new`), so
/// the chosen person gets disconnected. Leaving never counts.
#[must_use]
pub fn joins(target: Option<u64>, user: u64, old: Option<u64>, new: Option<u64>) -> bool {
   target == Some(user) && new.is_some() && old != new
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_saved_target() {
      assert_eq!(target("123"), Some(123));
      assert_eq!(target(" 123 "), Some(123));
      assert_eq!(target(""), None);
      assert_eq!(target("0"), None);
      assert_eq!(target("not-a-person"), None);
   }

   #[test]
   fn checks_move_members() {
      assert!(can_move(&(1u64 << 24).to_string()));
      assert!(can_move(&((1u64 << 24) | 8).to_string()));
      assert!(!can_move("8"));
      assert!(!can_move(""));
      assert!(!can_move("lots"));
   }

   #[test]
   fn only_joining_or_moving_counts() {
      assert!(joins(Some(7), 7, None, Some(9)));
      assert!(joins(Some(7), 7, Some(8), Some(9)));
      assert!(!joins(Some(7), 7, Some(9), Some(9)));
      assert!(!joins(Some(7), 7, Some(9), None));
      assert!(!joins(Some(7), 8, None, Some(9)));
      assert!(!joins(None, 7, None, Some(9)));
   }
}
