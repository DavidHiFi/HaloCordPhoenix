//! Which pin request a press makes.

/// Discord's pin routes for a message: the current one, then the older one some builds still
/// answer when the current one is missing.
pub fn routes(channel: u64, message: u64) -> [String; 2] {
   [format!("/channels/{channel}/messages/pins/{message}"), format!("/channels/{channel}/pins/{message}")]
}

/// Whether the pin row (or the unpin row) shows on a message that is or is not pinned.
pub const fn shows(unpin_row: bool, pinned: bool) -> bool {
   unpin_row == pinned
}

/// Why Discord refused, in a few words.
pub fn refusal(status: u16) -> &'static str {
   match status {
      403 => "you cannot pin messages here",
      404 => "the message is gone",
      429 => "Discord asked to slow down",
      400 => "the channel has too many pins",
      _ => "Discord refused it",
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_routes() {
      assert_eq!(routes(1, 2), ["/channels/1/messages/pins/2".to_owned(), "/channels/1/pins/2".to_owned()]);
   }

   #[test]
   fn names_the_row_and_refusals() {
      assert!(shows(true, true));
      assert!(shows(false, false));
      assert!(!shows(false, true));
      assert_eq!(refusal(403), "you cannot pin messages here");
      assert_eq!(refusal(500), "Discord refused it");
   }
}
