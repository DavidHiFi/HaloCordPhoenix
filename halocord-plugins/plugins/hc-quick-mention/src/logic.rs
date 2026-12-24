pub const DEFAULT_LABEL: &str = "Quick Mention";

#[must_use]
pub fn menu_label(label: String) -> String {
   if label.trim().is_empty() {
      DEFAULT_LABEL.to_owned()
   } else {
      label
   }
}

/// The author to mention when the message belongs to the open chat and its message box exists.
#[must_use]
pub fn mention_target(
   message_channel: Option<u64>,
   open_channel: impl FnOnce() -> Option<u64>,
   author: impl FnOnce() -> Option<u64>,
   composer_available: impl FnOnce() -> bool,
) -> Option<u64> {
   let channel = message_channel?;
   if open_channel() != Some(channel) {
      return None;
   }
   let id = author()?;
   composer_available().then_some(id)
}

#[must_use]
pub fn mentionable_author(
   id: Option<u64>,
   include_bots: bool,
   is_bot: impl FnOnce() -> bool,
) -> Option<u64> {
   id.filter(|&id| id != 0 && (include_bots || !is_bot()))
}

#[cfg(test)]
mod tests {
   use super::{
      DEFAULT_LABEL,
      mention_target,
      mentionable_author,
      menu_label,
   };

   #[test]
   fn accepts_a_current_chat_message_with_a_composer() {
      assert_eq!(mention_target(Some(1), || Some(1), || Some(2), || true), Some(2));
   }

   #[test]
   fn skips_author_and_draft_reads_after_switching_chats() {
      for open_channel in [Some(3), None] {
         assert_eq!(
            mention_target(
               Some(1),
               || open_channel,
               || panic!("unrelated author"),
               || panic!("unrelated draft"),
            ),
            None,
         );
      }
   }

   #[test]
   fn skips_chat_lookup_for_a_message_without_a_channel() {
      assert_eq!(
         mention_target(
            None,
            || panic!("no channel to compare"),
            || panic!("unrelated author"),
            || panic!("unrelated draft"),
         ),
         None,
      );
   }

   #[test]
   fn unavailable_composer_or_author_disables_the_action() {
      assert_eq!(mention_target(Some(1), || Some(1), || Some(2), || false), None);
      assert_eq!(
         mention_target(Some(1), || Some(1), || None, || panic!("unneeded draft")),
         None,
      );
   }

   #[test]
   fn checks_bot_status_only_when_bots_are_excluded() {
      assert_eq!(mentionable_author(Some(2), true, || panic!("bots allowed")), Some(2));
      assert_eq!(mentionable_author(Some(2), false, || true), None);
      assert_eq!(mentionable_author(Some(2), false, || false), Some(2));
   }

   #[test]
   fn rejects_missing_and_invalid_author_ids() {
      for id in [None, Some(0)] {
         assert_eq!(mentionable_author(id, false, || panic!("no valid author")), None);
      }
   }

   #[test]
   fn keeps_custom_labels_and_uses_the_default_for_blank_labels() {
      assert_eq!(menu_label("Tag author".to_owned()), "Tag author");
      assert_eq!(menu_label(String::new()), DEFAULT_LABEL);
      assert_eq!(menu_label(" \t".to_owned()), DEFAULT_LABEL);
   }
}
