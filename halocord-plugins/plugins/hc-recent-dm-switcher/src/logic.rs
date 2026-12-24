//! The recent-DM list and the stepping through it, as Equicord's
//! RecentDMSwitcher does: most recently opened DM first, stepping wraps
//! around both ends. Sunbird shortcuts fire on press only (there is no
//! key-up event), so a held Ctrl+Tab becomes repeated presses: each press
//! steps and lands, and a pause starts a fresh run from the top.

/// Milliseconds without a press before the next press starts a new run.
pub const IDLE_MS: u64 = 1500;

/// Cleans a saved or in-progress list: drops zeros and repeats, keeps the
/// first occurrence of each, and caps the length.
#[must_use]
pub fn cleaned(ids: &[u64], cap: usize) -> Vec<u64> {
   let mut out: Vec<u64> = Vec::new();
   for &id in ids {
      if id != 0 && !out.contains(&id) {
         out.push(id);
         if out.len() >= cap {
            break;
         }
      }
   }
   out
}

/// Pushes an id to the front of the list, de-duplicated and capped.
#[must_use]
pub fn front(list: &[u64], id: u64, cap: usize) -> Vec<u64> {
   let mut rest: Vec<u64> = list.iter().copied().filter(|held| *held != id).collect();
   rest.insert(0, id);
   cleaned(&rest, cap)
}

/// The index a press lands on: from none, the first press goes one step
/// past the start like the original (so the second DM), wrapping at both
/// ends. None when the list holds at most one.
#[must_use]
pub fn stepped(current: Option<usize>, len: usize, forward: bool) -> Option<usize> {
   if len <= 1 {
      return None;
   }
   let at = current.unwrap_or(0);
   let len = len as i64;
   let at = if forward { (at as i64 + 1).rem_euclid(len) } else { (at as i64 - 1).rem_euclid(len) };
   #[expect(clippy::cast_sign_loss, reason = "rem_euclid stays in range")]
   Some(at as usize)
}

/// The page of `page_size` holding `index`: its start, its (exclusive) end,
/// the page number and the page count, for the picker's dots.
#[must_use]
pub fn page(index: usize, len: usize, page_size: usize) -> (usize, usize, usize, usize) {
   let page_size = page_size.max(1);
   let pages = len.div_ceil(page_size).max(1);
   let current = (index / page_size).min(pages - 1);
   let start = current * page_size;
   (start, (start + page_size).min(len), current, pages)
}

/// Ids kept as one comma list.
#[must_use]
pub fn id_list(text: &str) -> Vec<u64> {
   text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

/// Ids as the comma list they are kept in.
#[must_use]
pub fn id_text(ids: &[u64]) -> String {
   ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

/// Keys like `ctrl+tab`, which need Ctrl or Alt so typing never sets them
/// off. The key is kept lower case, as GPUI names it.
#[derive(PartialEq, Eq, Debug)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

#[must_use]
pub fn shortcut(text: &str) -> Option<Keys> {
   let mut keys = Keys { key: String::new(), ctrl: false, shift: false, alt: false };
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_lowercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lists() {
      assert_eq!(cleaned(&[0, 5, 5, 9, 0, 3], 2), [5, 9]);
      assert_eq!(front(&[5, 9, 3], 9, 20), [9, 5, 3]);
      assert_eq!(front(&[], 7, 20), [7]);
      assert_eq!(id_list("3, 7,x,9"), [3, 7, 9]);
      assert_eq!(id_text(&[3, 7]), "3,7");
   }

   #[test]
   fn stepping() {
      assert_eq!(stepped(None, 4, true), Some(1));
      assert_eq!(stepped(None, 4, false), Some(3));
      assert_eq!(stepped(Some(3), 4, true), Some(0));
      assert_eq!(stepped(Some(0), 4, false), Some(3));
      assert_eq!(stepped(Some(0), 1, true), None);
      assert_eq!(stepped(None, 0, true), None);
   }

   #[test]
   fn pages() {
      assert_eq!(page(0, 20, 5), (0, 5, 0, 4));
      assert_eq!(page(7, 20, 5), (5, 10, 1, 4));
      assert_eq!(page(19, 20, 5), (15, 20, 3, 4));
      assert_eq!(page(0, 3, 5), (0, 3, 0, 1));
   }

   #[test]
   fn keys() {
      assert_eq!(shortcut("ctrl+tab").map(|keys| keys.key), Some("tab".to_owned()));
      assert_eq!(shortcut("ctrl+shift+tab").map(|keys| (keys.key, keys.shift)), Some(("tab".to_owned(), true)));
      assert_eq!(shortcut("tab"), None);
      assert_eq!(shortcut(""), None);
   }
}
