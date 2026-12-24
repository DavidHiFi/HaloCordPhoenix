//! Which badges a channel row gets.

use std::collections::HashMap;

pub const NSFW: u32 = 6100;
pub const LOCKED: u32 = 6101;
pub const RULES: u32 = 6102;
/// Any channel type the list below does not name.
pub const UNKNOWN: u32 = 9999;

/// Every badge: its id (a channel type, or one of the marks above), settings key stem, label
/// and colour, as the original shipped them.
pub const KINDS: [(u32, &str, &str, u32); 15] = [
   (0, "text", "Text", 0xFF58_65F2),
   (2, "voice", "Voice", 0xFF3B_A55D),
   (4, "category", "Category", 0xFF4F_545C),
   (5, "announcement", "News", 0xFFFA_A61A),
   (10, "announcementThread", "News Thread", 0xFF72_89DA),
   (11, "publicThread", "Thread", 0xFF72_89DA),
   (12, "privateThread", "Private Thread", 0xFF72_89DA),
   (13, "stage", "Stage", 0xFF58_65F2),
   (14, "directory", "Directory", 0xFFFA_A61A),
   (15, "forum", "Forum", 0xFF58_65F2),
   (16, "media", "Media", 0xFF58_65F2),
   (NSFW, "nsfw", "NSFW", 0xFFE9_1E63),
   (LOCKED, "locked", "Locked", 0xFFB9_BBBE),
   (RULES, "rules", "Rules", 0xFF58_65F2),
   (UNKNOWN, "unknown", "Unknown", 0xFF74_7F8D),
];

/// The badge id for a channel type.
pub fn kind(channel_type: u32) -> u32 {
   if KINDS.iter().any(|(id, ..)| *id == channel_type && *id < NSFW) { channel_type } else { UNKNOWN }
}

/// What the plugin knows about one channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
   pub channel_type: u32,
   pub nsfw:         bool,
   pub locked:       bool,
   pub rules:        bool,
}

/// How one badge looks, from the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
   pub show:  bool,
   pub label: String,
   pub color: u32,
}

/// The badges for `info`, in order: locked, NSFW, rules, then the channel type.
pub fn badges(info: Info, one: bool, look: &dyn Fn(u32) -> Look) -> Vec<(String, u32)> {
   let own = kind(info.channel_type);
   if !look(own).show {
      return Vec::new();
   }
   let marks = [(LOCKED, info.locked), (NSFW, info.nsfw), (RULES, info.rules)];
   let mut ids: Vec<u32> = marks.iter().filter(|(id, on)| *on && look(*id).show).map(|(id, _)| *id).collect();
   if one {
      ids.truncate(1);
      if ids.is_empty() {
         ids.push(own);
      }
   } else {
      ids.push(own);
   }
   ids.into_iter().map(look).filter(|look| !look.label.trim().is_empty()).map(|look| (look.label, look.color)).collect()
}

/// `#rrggbb`, `rrggbb` or `#rgb` as opaque ARGB.
pub fn hex(text: &str) -> Option<u32> {
   let digits = text.trim().trim_start_matches('#');
   let full = match digits.len() {
      3 => digits.chars().flat_map(|c| [c, c]).collect(),
      6 => digits.to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&full, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}

/// Channel facts by id, cleared when full so it never grows past `most`.
#[derive(Debug)]
pub struct Known {
   map:  HashMap<u64, Info>,
   most: usize,
}

impl Known {
   pub fn new(most: usize) -> Self {
      Self { map: HashMap::new(), most }
   }

   pub fn get(&self, id: u64) -> Option<Info> {
      self.map.get(&id).copied()
   }

   pub fn put(&mut self, id: u64, info: Info) {
      if self.map.len() >= self.most && !self.map.contains_key(&id) {
         self.map.clear();
      }
      self.map.insert(id, info);
   }

   pub fn forget(&mut self, id: u64) {
      self.map.remove(&id);
   }

   pub fn clear(&mut self) {
      self.map.clear();
   }

   #[cfg(test)]
   pub fn len(&self) -> usize {
      self.map.len()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn look(id: u32) -> Look {
      let (_, _, label, color) = KINDS.iter().find(|(kind, ..)| *kind == id).copied().unwrap();
      Look { show: id != 2, label: label.to_owned(), color }
   }

   #[test]
   fn names_types() {
      assert_eq!(kind(0), 0);
      assert_eq!(kind(15), 15);
      assert_eq!(kind(3), UNKNOWN);
      assert_eq!(kind(NSFW), UNKNOWN);
   }

   #[test]
   fn picks_badges() {
      let text = Info { channel_type: 0, ..Info::default() };
      assert_eq!(badges(text, false, &look), vec![("Text".to_owned(), 0xFF58_65F2)]);
      let marked = Info { channel_type: 0, nsfw: true, locked: true, rules: false };
      let all: Vec<String> = badges(marked, false, &look).into_iter().map(|(label, _)| label).collect();
      assert_eq!(all, ["Locked", "NSFW", "Text"]);
      let one: Vec<String> = badges(marked, true, &look).into_iter().map(|(label, _)| label).collect();
      assert_eq!(one, ["Locked"]);
      assert!(badges(Info { channel_type: 2, nsfw: true, ..Info::default() }, false, &look).is_empty());
      let blank = |id| Look { label: String::new(), ..look(id) };
      assert!(badges(text, false, &blank).is_empty());
   }

   #[test]
   fn reads_colours() {
      assert_eq!(hex("#5865f2"), Some(0xFF58_65F2));
      assert_eq!(hex("fff"), Some(0xFFFF_FFFF));
      assert_eq!(hex("nope"), None);
   }

   #[test]
   fn caps_the_cache() {
      let mut known = Known::new(2);
      known.put(1, Info::default());
      known.put(2, Info::default());
      known.put(2, Info::default());
      assert_eq!(known.len(), 2);
      known.put(3, Info::default());
      assert_eq!(known.len(), 1);
      known.forget(3);
      assert_eq!(known.get(3), None);
   }
}
