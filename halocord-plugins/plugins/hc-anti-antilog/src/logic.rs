//! Pure parts of Anti-Antilog, tested on the host.

/// Discord's suppress-embeds message flag.
pub const SUPPRESS_EMBEDS: u64 = 1 << 2;

/// Whether the suppress-embeds flag is set in `flags`.
#[must_use]
pub fn suppressed(flags: u64) -> bool {
   flags & SUPPRESS_EMBEDS != 0
}

/// Whether a new message's nonce is an antilog dedupe nonce to take out: the
/// message carries one, it is not the optimistic local copy (id and nonce
/// equal), and it is not your own confirmation unless own messages included.
#[must_use]
pub fn strip_nonce(block: bool, has_nonce: bool, id_is_nonce: bool, author_is_me: bool, include_own: bool) -> bool {
   block && has_nonce && !id_is_nonce && (!author_is_me || include_own)
}

/// Which old embeds an edit removed, by index into the old list. A jump into
/// suppress-embeds removes them all; otherwise the ones whose stable
/// fingerprint no longer appears among the incoming embeds are removed.
/// Without incoming embeds there is nothing to compare, unless the message
/// was just suppressed.
#[must_use]
pub fn removed_embeds(
   old_fingerprints: &[String],
   new_fingerprints: &[String],
   incoming_present: bool,
   was_suppressed: bool,
   now_suppressed: bool,
) -> Vec<usize> {
   if !was_suppressed && now_suppressed {
      return (0..old_fingerprints.len()).collect();
   }
   if !incoming_present {
      return Vec::new();
   }
   old_fingerprints
      .iter()
      .enumerate()
      .filter(|(_, fingerprint)| !new_fingerprints.contains(fingerprint))
      .map(|(index, _)| index)
      .collect()
}

/// Which old attachments an edit removed, by index into the old list: the
/// ones whose id the incoming list no longer has.
#[must_use]
pub fn removed_attachments(old_ids: &[u64], new_ids: &[u64]) -> Vec<usize> {
   old_ids
      .iter()
      .enumerate()
      .filter(|(_, id)| !new_ids.contains(id))
      .map(|(index, _)| index)
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn owned(list: &[&str]) -> Vec<String> {
      list.iter().map(|item| (*item).to_owned()).collect()
   }

   #[test]
   fn nonce_rules() {
      assert!(strip_nonce(true, true, false, false, false));
      assert!(!strip_nonce(true, true, true, false, false));
      assert!(!strip_nonce(true, false, false, false, false));
      assert!(!strip_nonce(false, true, false, false, false));
      assert!(!strip_nonce(true, true, false, true, false));
      assert!(strip_nonce(true, true, false, true, true));
   }

   #[test]
   fn removed_embed_rules() {
      let old = owned(&["a", "b", "c"]);
      assert_eq!(removed_embeds(&old, &owned(&["b"]), true, false, false), vec![0, 2]);
      assert_eq!(removed_embeds(&old, &[], true, false, false), vec![0, 1, 2]);
      assert_eq!(removed_embeds(&old, &owned(&["a", "b", "c"]), true, false, false), Vec::<usize>::new());
      assert_eq!(removed_embeds(&old, &[], false, false, false), Vec::<usize>::new());
      assert_eq!(removed_embeds(&old, &[], false, false, true), vec![0, 1, 2]);
      assert_eq!(removed_embeds(&old, &owned(&["a"]), true, true, true), vec![1, 2]);
   }

   #[test]
   fn removed_attachment_rules() {
      assert_eq!(removed_attachments(&[1, 2, 3], &[2]), vec![0, 2]);
      assert_eq!(removed_attachments(&[1, 2], &[1, 2]), Vec::<usize>::new());
   }

   #[test]
   fn suppress_flag() {
      assert!(suppressed(4 | 64));
      assert!(!suppressed(64));
   }
}
