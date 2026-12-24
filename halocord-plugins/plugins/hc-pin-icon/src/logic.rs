//! The pinned message ids Pin Icon remembers, kept apart from the host calls so they can be tested.

use std::collections::{
   HashSet,
   VecDeque,
};

/// Message ids seen pinned, oldest first, never more than `limit`.
#[derive(Default)]
pub struct Pinned {
   order: VecDeque<u64>,
   ids:   HashSet<u64>,
}

impl Pinned {
   /// Reads ids saved by `to_json`, skipping anything that isn't one.
   #[must_use]
   pub fn parse(text: &str) -> Self {
      let mut pinned = Self::default();
      for part in text.trim().trim_start_matches('[').trim_end_matches(']').split(',') {
         if let Ok(id) = part.trim().trim_matches('"').parse::<u64>() {
            pinned.set(id, true, usize::MAX);
         }
      }
      pinned
   }

   /// A JSON list of the ids as strings, oldest first.
   #[must_use]
   pub fn to_json(&self) -> String {
      let parts: Vec<String> = self.order.iter().map(|id| format!("\"{id}\"")).collect();
      format!("[{}]", parts.join(","))
   }

   #[must_use]
   pub fn contains(&self, id: u64) -> bool {
      self.ids.contains(&id)
   }

   #[cfg(test)]
   #[must_use]
   pub fn len(&self) -> usize {
      self.order.len()
   }

   #[cfg(test)]
   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.order.is_empty()
   }

   /// Marks `id` pinned or not. Returns whether anything changed. The oldest ids go first once
   /// there are more than `limit`.
   pub fn set(&mut self, id: u64, pinned: bool, limit: usize) -> bool {
      if pinned {
         if !self.ids.insert(id) {
            return false;
         }
         self.order.push_back(id);
         self.trim(limit);
         true
      } else if self.ids.remove(&id) {
         self.order.retain(|kept| *kept != id);
         true
      } else {
         false
      }
   }

   /// Drops the oldest ids until at most `limit` are left.
   pub fn trim(&mut self, limit: usize) {
      while self.order.len() > limit {
         if let Some(old) = self.order.pop_front() {
            self.ids.remove(&old);
         }
      }
   }

}

/// A hex color like `#B5BAC1`, `fff` or `#80B5BAC1` as ARGB.
#[must_use]
pub fn color(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let value = u32::from_str_radix(hex, 16).ok()?;
   match hex.len() {
      3 => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         Some(0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
      },
      6 => Some(0xFF00_0000 | value),
      8 => Some(value),
      _ => None,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn pins_and_unpins() {
      let mut pinned = Pinned::default();
      assert!(pinned.set(11, true, 10));
      assert!(!pinned.set(11, true, 10));
      assert!(pinned.contains(11));
      assert!(pinned.set(11, false, 10));
      assert!(!pinned.set(11, false, 10));
      assert!(pinned.is_empty());
   }

   #[test]
   fn keeps_the_newest() {
      let mut pinned = Pinned::default();
      for id in 1..=5 {
         pinned.set(id, true, 3);
      }
      assert_eq!(pinned.len(), 3);
      assert!(!pinned.contains(2));
      assert!(pinned.contains(5));
   }

   #[test]
   fn saves_and_reads() {
      let mut pinned = Pinned::default();
      pinned.set(1_000_000_000_000_000_001, true, 10);
      pinned.set(42, true, 10);
      let text = pinned.to_json();
      assert_eq!(text, r#"["1000000000000000001","42"]"#);
      let back = Pinned::parse(&text);
      assert!(back.contains(42) && back.contains(1_000_000_000_000_000_001));
      assert!(Pinned::parse("[]").is_empty());
      assert!(Pinned::parse("nonsense").is_empty());
   }

   #[test]
   fn colors() {
      assert_eq!(color("#B5BAC1"), Some(0xFFB5_BAC1));
      assert_eq!(color("fff"), Some(0xFFFF_FFFF));
      assert_eq!(color("grey"), None);
   }
}
