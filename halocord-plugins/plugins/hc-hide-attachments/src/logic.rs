//! Plain pieces of Hide Attachments: the saved list of hidden messages.
//!
//! The list is kept as JSON text in plugin storage, an array of message ids,
//! so this side only reads and writes numbers without a JSON parser.

/// Reads ids out of saved JSON text like `[105, 206]`. Anything that is not a
/// plain unsigned number is skipped, so a damaged save reads as empty instead
/// of failing.
#[must_use]
pub fn load_ids(text: &str) -> Vec<u64> {
   let mut ids = Vec::new();
   let mut current: Option<u64> = None;
   let mut overflow = false;
   for ch in text.chars() {
      if ch.is_ascii_digit() {
         let digit = u64::from(ch as u8 - b'0');
         if !overflow {
            current = Some(match current {
               Some(value) => match value.checked_mul(10).and_then(|value| value.checked_add(digit)) {
                  Some(next) => next,
                  None => {
                     overflow = true;
                     0
                  },
               },
               None => digit,
            });
         }
      } else if let Some(value) = current.take() {
         if !overflow {
            ids.push(value);
         }
         overflow = false;
      }
   }
   if let Some(value) = current
      && !overflow
   {
      ids.push(value);
   }
   ids
}

/// Writes ids back as JSON text.
#[must_use]
pub fn save_ids(ids: &[u64]) -> String {
   let mut text = String::from("[");
   for (at, id) in ids.iter().enumerate() {
      if at > 0 {
         text.push(',');
      }
      text.push_str(&id.to_string());
   }
   text.push(']');
   text
}

/// Toggles `id` in the list. Hiding past `cap` keeps the newest `cap` ids, so
/// the saved list stays a bounded size.
pub fn toggle(ids: &mut Vec<u64>, id: u64, cap: usize) {
   if let Some(at) = ids.iter().position(|kept| *kept == id) {
      ids.remove(at);
      return;
   }
   ids.push(id);
   if cap > 0 && ids.len() > cap {
      let drop = ids.len() - cap;
      ids.drain(..drop);
   }
}

/// The label drawn under a hidden message. An empty setting falls back to the
/// original plugin's words.
#[must_use]
pub fn label(text: &str) -> String {
   let text = text.trim();
   if text.is_empty() {
      "Media Hidden".to_owned()
   } else {
      text.to_owned()
   }
}

/// Whether the menu rows show for a message: any of its media counts.
#[must_use]
pub fn has_media(attachments: usize, embeds: usize, stickers: usize, components: usize, snapshots: bool) -> bool {
   attachments > 0 || embeds > 0 || stickers > 0 || components > 0 || snapshots
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_and_writes_ids() {
      assert_eq!(load_ids("[105, 206]"), vec![105, 206]);
      assert_eq!(load_ids("[]"), Vec::<u64>::new());
      assert_eq!(load_ids("garbage"), Vec::<u64>::new());
      assert_eq!(load_ids("[1,x,22]"), vec![1, 22]);
      assert_eq!(save_ids(&[105, 206]), "[105,206]");
      assert_eq!(save_ids(&[]), "[]");
   }

   #[test]
   fn huge_numbers_do_not_wrap() {
      assert!(load_ids(&format!("[{}5]", "9".repeat(30))).is_empty());
   }

   #[test]
   fn toggles_and_caps() {
      let mut ids = vec![1, 2];
      toggle(&mut ids, 3, 10);
      assert_eq!(ids, vec![1, 2, 3]);
      toggle(&mut ids, 2, 10);
      assert_eq!(ids, vec![1, 3]);
      toggle(&mut ids, 4, 2);
      assert_eq!(ids, vec![3, 4]);
      toggle(&mut ids, 5, 0);
      assert_eq!(ids, vec![3, 4, 5]);
   }

   #[test]
   fn label_falls_back() {
      assert_eq!(label(""), "Media Hidden");
      assert_eq!(label("  "), "Media Hidden");
      assert_eq!(label(" Gone "), "Gone");
   }

   #[test]
   fn media_counts() {
      assert!(!has_media(0, 0, 0, 0, false));
      assert!(has_media(1, 0, 0, 0, false));
      assert!(has_media(0, 0, 0, 0, true));
   }
}
