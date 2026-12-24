/// One place the switcher can take you. Guild 0 means a DM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loc {
   pub guild:   u64,
   pub channel: u64,
}

/// Adds `loc` to the front, most recent first, dropping repeats and the tail
/// past `max`.
pub fn front(list: &mut Vec<Loc>, loc: Loc, max: usize) {
   list.retain(|one| *one != loc);
   list.insert(0, loc);
   list.truncate(max.max(1));
}

/// Toggles a star. True when now starred.
pub fn toggle_star(starred: &mut Vec<Loc>, loc: Loc) -> bool {
   if starred.contains(&loc) {
      starred.retain(|one| *one != loc);
      false
   } else {
      starred.push(loc);
      true
   }
}

/// Removes a place from both lists. True when it was there.
pub fn remove(recents: &mut Vec<Loc>, starred: &mut Vec<Loc>, loc: Loc) -> bool {
   let before = recents.len() + starred.len();
   recents.retain(|one| *one != loc);
   starred.retain(|one| *one != loc);
   recents.len() + starred.len() != before
}

/// Starred places first (when asked), then recents, each place once.
#[must_use]
pub fn ordered(recents: &[Loc], starred: &[Loc], starred_first: bool) -> Vec<Loc> {
   let mut out: Vec<Loc> = Vec::new();
   let mut push = |loc: &Loc| {
      if !out.contains(loc) {
         out.push(*loc);
      }
   };
   if starred_first {
      starred.iter().for_each(&mut push);
      recents.iter().for_each(&mut push);
   } else {
      recents.iter().for_each(&mut push);
   }
   out
}

/// Keeps places whose name contains the filter text, case-insensitively.
#[must_use]
pub fn filtered(places: &[Loc], names: &dyn Fn(&Loc) -> Option<String>, text: &str) -> Vec<Loc> {
   let needle = text.trim().to_lowercase();
   if needle.is_empty() {
      return places.to_vec();
   }
   places
      .iter()
      .filter(|loc| {
         names(loc)
            .map(|name| name.to_lowercase().contains(&needle))
            .unwrap_or(false)
      })
      .copied()
      .collect()
}

/// Saves places as `guild,channel` lines.
#[must_use]
pub fn encode(list: &[Loc]) -> String {
   list.iter().map(|loc| format!("{},{}", loc.guild, loc.channel)).collect::<Vec<_>>().join("\n")
}

/// Reads saved places back. Bad lines are skipped, repeats dropped.
#[must_use]
pub fn decode(text: &str) -> Vec<Loc> {
   let mut out: Vec<Loc> = Vec::new();
   for line in text.lines() {
      let mut parts = line.trim().split(',');
      let (Some(guild), Some(channel)) = (
         parts.next().and_then(|one| one.trim().parse().ok()),
         parts.next().and_then(|one| one.trim().parse().ok()),
      ) else {
         continue;
      };
      let loc = Loc { guild, channel };
      if !out.contains(&loc) {
         out.push(loc);
      }
   }
   out
}

/// A keyboard shortcut: one key and its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

/// Parses `ctrl+shift+t`-style text. None when there is no key.
#[must_use]
pub fn keys(text: &str) -> Option<Keys> {
   let mut keys = Keys { key: String::new(), ctrl: false, shift: false, alt: false };
   for part in text.split('+') {
      match part.trim().to_lowercase().as_str() {
         "ctrl" | "control" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" => keys.alt = true,
         other if !other.is_empty() => keys.key = other.to_owned(),
         _ => {},
      }
   }
   if keys.key.is_empty() {
      None
   } else {
      Some(keys)
   }
}

/// The largest recent list a setting may ask for.
#[must_use]
pub fn cap(value: f64) -> usize {
   if value.is_finite() {
      let count = value.clamp(2.0, 100.0);
      count as usize
   } else {
      25
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Loc,
      cap,
      decode,
      encode,
      filtered,
      front,
      keys,
      ordered,
      remove,
      toggle_star,
   };

   fn loc(guild: u64, channel: u64) -> Loc {
      Loc { guild, channel }
   }

   #[test]
   fn front_dedupes_and_caps() {
      let mut list = vec![loc(0, 1), loc(0, 2)];
      front(&mut list, loc(0, 2), 25);
      assert_eq!(list, [loc(0, 2), loc(0, 1)]);
      front(&mut list, loc(0, 3), 2);
      assert_eq!(list, [loc(0, 3), loc(0, 2)]);
   }

   #[test]
   fn stars_toggle_and_remove() {
      let mut starred = Vec::new();
      assert!(toggle_star(&mut starred, loc(1, 2)));
      assert!(!toggle_star(&mut starred, loc(1, 2)));
      let mut recents = vec![loc(1, 2)];
      toggle_star(&mut starred, loc(1, 2));
      assert!(remove(&mut recents, &mut starred, loc(1, 2)));
      assert!(recents.is_empty() && starred.is_empty());
   }

   #[test]
   fn ordering_puts_stars_first_once() {
      let recents = vec![loc(0, 1), loc(0, 2)];
      let starred = vec![loc(0, 2)];
      assert_eq!(ordered(&recents, &starred, true), [loc(0, 2), loc(0, 1)]);
      assert_eq!(ordered(&recents, &starred, false), [loc(0, 1), loc(0, 2)]);
   }

   #[test]
   fn filter_matches_names() {
      let places = vec![loc(0, 1), loc(0, 2)];
      let names = |place: &Loc| Some(if place.channel == 1 { "general".to_owned() } else { "random".to_owned() });
      assert_eq!(filtered(&places, &names, "GEN"), [loc(0, 1)]);
      assert_eq!(filtered(&places, &names, ""), places);
   }

   #[test]
   fn saved_round_trips() {
      let list = vec![loc(0, 1), loc(5, 2)];
      assert_eq!(decode(&encode(&list)), list);
      assert_eq!(decode("junk\n0,9\n0,9"), [loc(0, 9)]);
   }

   #[test]
   fn shortcuts_parse() {
      assert_eq!(keys("ctrl+tab"), Some(super::Keys { key: "tab".to_owned(), ctrl: true, shift: false, alt: false }));
      assert_eq!(keys("ctrl+shift+t").map(|one| (one.key, one.ctrl, one.shift)), Some(("t".to_owned(), true, true)));
      assert_eq!(keys("ctrl+"), None);
      assert_eq!(keys(""), None);
   }

   #[test]
   fn cap_clamps() {
      assert_eq!(cap(25.0), 25);
      assert_eq!(cap(1.0), 2);
      assert_eq!(cap(500.0), 100);
      assert_eq!(cap(f64::NAN), 25);
   }
}
