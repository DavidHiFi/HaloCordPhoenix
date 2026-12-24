//! Pure parts of Auto Jump to Message, tested on the host.

/// Whether to jump to a notification's chat: not muted, and either jumps are
/// always welcome or that chat is not already the one open on screen.
#[must_use]
pub fn should_jump(only_when_unfocused: bool, open: Option<u64>, target: u64, muted: bool) -> bool {
   !muted && (!only_when_unfocused || open != Some(target))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn jump_rules() {
      assert!(should_jump(true, Some(1), 2, false));
      assert!(!should_jump(true, Some(2), 2, false), "already looking at it");
      assert!(should_jump(false, Some(2), 2, false));
      assert!(!should_jump(false, Some(1), 2, true), "muted");
      assert!(should_jump(true, None, 2, false));
   }
}
