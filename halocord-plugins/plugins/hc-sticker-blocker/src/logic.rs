//! The block list and the words shown for a blocked sticker.

/// A sticker as the plugin remembers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sticker {
   pub id:   u64,
   pub name: String,
}

/// The ids in the setting, which the original joins with a comma and a space.
pub fn ids(setting: &str) -> Vec<u64> {
   let mut found = Vec::new();
   for id in setting.split(',').filter_map(|id| id.trim().parse().ok()) {
      if !found.contains(&id) {
         found.push(id);
      }
   }
   found
}

pub fn joined(ids: &[u64]) -> String {
   ids.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")
}

/// The list with `id` in it, or out of it.
pub fn with(mut ids: Vec<u64>, id: u64, blocked: bool) -> Vec<u64> {
   ids.retain(|known| *known != id);
   if blocked {
      ids.push(id);
   }
   ids
}

/// What a menu row says. A message with several stickers has a numbered row for
/// each one after the first.
pub fn label(written: &str, fallback: &str, index: u32) -> String {
   let written = written.trim();
   let name = if written.is_empty() { fallback } else { written };
   if index == 0 {
      name.to_owned()
   } else {
      format!("{name} {}", index + 1)
   }
}

/// The original's message for each blocked sticker.
pub fn details(stickers: &[Sticker]) -> String {
   stickers
      .iter()
      .map(|sticker| format!("Blocked Sticker. ID: {}, NAME: {}", sticker.id, sticker.name))
      .collect::<Vec<_>>()
      .join("; ")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_and_writes_the_original_list() {
      assert_eq!(ids(""), Vec::<u64>::new());
      assert_eq!(ids(", 111, 222"), [111, 222]);
      assert_eq!(ids("111,x,111"), [111]);
      assert_eq!(joined(&[111, 222]), "111, 222");
   }

   #[test]
   fn blocks_and_unblocks() {
      assert_eq!(with(vec![1, 2], 3, true), [1, 2, 3]);
      assert_eq!(with(vec![1, 2], 1, false), [2]);
      assert_eq!(with(vec![1], 1, true), [1]);
   }

   #[test]
   fn numbers_the_rows_after_the_first() {
      assert_eq!(label(" ", "Block Sticker", 0), "Block Sticker");
      assert_eq!(label("Hide", "Block Sticker", 2), "Hide 3");
   }

   #[test]
   fn names_each_sticker() {
      let cat = Sticker {
         id:   1,
         name: "cat".to_owned(),
      };
      assert_eq!(details(&[cat]), "Blocked Sticker. ID: 1, NAME: cat");
   }
}
