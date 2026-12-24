//! Local edits and deletes, keyed by channel and message. Kept free of the SDK
//! so it tests on the host.

/// One message changed on this device only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
   pub channel: u64,
   pub message: u64,
   /// The text as Discord sent it, when known. Kept so restoring is exact.
   pub original: String,
   pub edited:   String,
}

/// The edits for `channel` and `message`, if any.
impl Edit {
   #[must_use]
   pub const fn is(&self, channel: u64, message: u64) -> bool {
      self.channel == channel && self.message == message
   }
}

/// The edited text for a message, if it was edited locally.
#[must_use]
pub fn edited(edits: &[Edit], channel: u64, message: u64) -> Option<&str> {
   edits.iter().find(|edit| edit.is(channel, message)).map(|edit| edit.edited.as_str())
}

/// Puts `edit` in the list, replacing any earlier edit of the same message.
pub fn put(edits: &mut Vec<Edit>, edit: Edit) {
   if let Some(held) = edits.iter_mut().find(|held| held.is(edit.channel, edit.message)) {
      held.original = edit.original;
      held.edited = edit.edited;
   } else {
      edits.push(edit);
   }
}

/// Takes the edit of a message out of the list, if it had one.
pub fn take(edits: &mut Vec<Edit>, channel: u64, message: u64) -> Option<Edit> {
   let at = edits.iter().position(|edit| edit.is(channel, message))?;
   Some(edits.remove(at))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn sample() -> Edit {
      Edit { channel: 1, message: 2, original: "hi".to_owned(), edited: "bye".to_owned() }
   }

   #[test]
   fn finds_edits_by_channel_and_message() {
      let edits = vec![sample()];
      assert_eq!(edited(&edits, 1, 2), Some("bye"));
      assert_eq!(edited(&edits, 1, 3), None);
      assert_eq!(edited(&edits, 9, 2), None);
   }

   #[test]
   fn putting_replaces_the_same_message() {
      let mut edits = vec![sample()];
      put(&mut edits, Edit { channel: 1, message: 2, original: "hi".to_owned(), edited: "again".to_owned() });
      assert_eq!(edits.len(), 1);
      assert_eq!(edited(&edits, 1, 2), Some("again"));
   }

   #[test]
   fn taking_restores_the_original() {
      let mut edits = vec![sample()];
      let taken = take(&mut edits, 1, 2);
      assert_eq!(taken.map(|edit| edit.original), Some("hi".to_owned()));
      assert!(edits.is_empty());
      assert_eq!(take(&mut edits, 1, 2), None);
   }
}
