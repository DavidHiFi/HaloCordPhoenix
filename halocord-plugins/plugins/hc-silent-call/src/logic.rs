//! Which rings to stop, kept apart from the host calls so it can be tested.

/// Discord's channel types for a 1-on-1 DM and a group DM.
pub const DM: u64 = 1;
pub const GROUP_DM: u64 = 3;

/// The channel a `POST /channels/{id}/call/ring` names.
pub fn ring_channel(path: &str) -> Option<u64> {
   let rest = path.split('?').next()?.strip_prefix("/channels/")?;
   let (id, tail) = rest.split_once('/')?;
   if tail != "call/ring" {
      return None;
   }
   id.parse().ok()
}

/// Whether a ring in a channel of type `kind` is stopped, as the original decided it.
pub fn blocks(enabled: bool, dm: bool, group: bool, kind: u64) -> bool {
   enabled && ((kind == GROUP_DM && group) || (kind == DM && dm))
}

/// The chat bar button's words, the original's tooltip.
pub fn label(enabled: bool) -> &'static str {
   if enabled {
      "Silent Call: Enabled (Will NOT ring)"
   } else {
      "Silent Call: Disabled (Will ring)"
   }
}

/// The `/silentcall` answer.
pub fn reply(enabled: bool) -> String {
   let state = if enabled { "enabled (no ringing)" } else { "disabled (normal ringing)" };
   format!("Silent Call is now **{state}**.")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_the_ring_channel() {
      assert_eq!(ring_channel("/channels/123/call/ring"), Some(123));
      assert_eq!(ring_channel("/channels/123/call/ring?x=1"), Some(123));
      assert_eq!(ring_channel("/channels/123/call/stop-ringing"), None);
      assert_eq!(ring_channel("/channels/abc/call/ring"), None);
      assert_eq!(ring_channel("/users/123/call/ring"), None);
   }

   #[test]
   fn blocks_like_the_original() {
      assert!(blocks(true, true, true, DM));
      assert!(blocks(true, true, true, GROUP_DM));
      assert!(!blocks(false, true, true, DM));
      assert!(!blocks(true, false, true, DM));
      assert!(blocks(true, false, true, GROUP_DM));
      assert!(!blocks(true, true, false, GROUP_DM));
      assert!(!blocks(true, true, true, 0));
   }

   #[test]
   fn words_match_the_original() {
      assert_eq!(label(true), "Silent Call: Enabled (Will NOT ring)");
      assert_eq!(reply(false), "Silent Call is now **disabled (normal ringing)**.");
   }
}
