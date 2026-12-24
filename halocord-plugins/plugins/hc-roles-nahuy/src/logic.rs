//! Pure helpers for Roles Nahuy, kept apart so they can be tested without the host.

/// Discord's permission bits, by their names in the app.
const NAMES: [(u32, &str); 50] = [
   (0, "Create Invite"),
   (1, "Kick Members"),
   (2, "Ban Members"),
   (3, "Administrator"),
   (4, "Manage Channels"),
   (5, "Manage Server"),
   (6, "Add Reactions"),
   (7, "View Audit Log"),
   (8, "Priority Speaker"),
   (9, "Video"),
   (10, "View Channel"),
   (11, "Send Messages"),
   (12, "Send TTS Messages"),
   (13, "Manage Messages"),
   (14, "Embed Links"),
   (15, "Attach Files"),
   (16, "Read Message History"),
   (17, "Mention Everyone"),
   (18, "Use External Emoji"),
   (19, "View Server Insights"),
   (20, "Connect"),
   (21, "Speak"),
   (22, "Mute Members"),
   (23, "Deafen Members"),
   (24, "Move Members"),
   (25, "Use Voice Activity"),
   (26, "Change Nickname"),
   (27, "Manage Nicknames"),
   (28, "Manage Roles"),
   (29, "Manage Webhooks"),
   (30, "Manage Expressions"),
   (31, "Use Application Commands"),
   (32, "Request to Speak"),
   (33, "Manage Events"),
   (34, "Manage Threads"),
   (35, "Create Public Threads"),
   (36, "Create Private Threads"),
   (37, "Use External Stickers"),
   (38, "Send Messages in Threads"),
   (39, "Use Activities"),
   (40, "Timeout Members"),
   (41, "View Monetization Analytics"),
   (42, "Use Soundboard"),
   (43, "Create Expressions"),
   (44, "Create Events"),
   (45, "Use External Sounds"),
   (46, "Send Voice Messages"),
   (49, "Create Polls"),
   (50, "Use External Apps"),
   (51, "Pin Messages"),
];

/// The names of the permissions set in `bits`, unknown bits by number.
pub fn names(bits: u64) -> Vec<String> {
   (0..64)
      .filter(|bit| bits & (1 << bit) != 0)
      .map(|bit| {
         NAMES
            .iter()
            .find(|(known, _)| u64::from(*known) == bit)
            .map_or_else(|| format!("Permission {bit}"), |(_, name)| (*name).to_owned())
      })
      .collect()
}

/// One channel or category, cut down to what matters here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
   pub id:       u64,
   pub name:     String,
   pub category: bool,
   pub parent:   Option<u64>,
   pub position: i64,
   /// The role's own allow and deny here, when it has any.
   pub rule:     Option<(u64, u64)>,
}

/// Where a role has its own rules, and which channels take theirs from their category.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
   pub categories: Vec<Place>,
   pub own:        Vec<Place>,
   pub follows:    Vec<Place>,
}

pub fn sort(places: &[Place]) -> Report {
   let mut sorted = places.to_vec();
   sorted.sort_by_key(|place| (place.position, place.id));
   let rule_of = |id: u64| places.iter().find(|place| place.id == id).and_then(|place| place.rule);
   let mut report = Report::default();
   for place in sorted {
      if place.category {
         if place.rule.is_some() {
            report.categories.push(place);
         }
         continue;
      }
      let parent = place.parent.and_then(rule_of);
      match (place.rule, parent) {
         (Some(own), Some(parent)) if own == parent => report.follows.push(place),
         (Some(_), _) => report.own.push(place),
         _ => {},
      }
   }
   report
}

/// "allows A, B; denies C", or "no changes" when both are empty.
pub fn rule_text((allow, deny): (u64, u64)) -> String {
   let mut parts = Vec::new();
   if allow != 0 {
      parts.push(format!("allows {}", names(allow).join(", ")));
   }
   if deny != 0 {
      parts.push(format!("denies {}", names(deny).join(", ")));
   }
   if parts.is_empty() { "no changes".to_owned() } else { parts.join("; ") }
}

/// Cuts `text` to `limit` characters on a line break, saying how many lines were left out.
pub fn fit(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let lines: Vec<&str> = text.lines().collect();
   let mut out = String::new();
   for (at, line) in lines.iter().enumerate() {
      let left = lines.len() - at;
      let tail = format!("\n…and {left} more lines");
      if out.chars().count() + line.chars().count() + 1 + tail.chars().count() > limit {
         out.push_str(&tail);
         return out;
      }
      if !out.is_empty() {
         out.push('\n');
      }
      out.push_str(line);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn place(id: u64, category: bool, parent: Option<u64>, rule: Option<(u64, u64)>) -> Place {
      Place { id, name: format!("c{id}"), category, parent, position: id as i64, rule }
   }

   #[test]
   fn names_bits() {
      assert_eq!(names(1 << 10 | 1 << 11), ["View Channel", "Send Messages"]);
      assert_eq!(names(1 << 47), ["Permission 47"]);
   }

   #[test]
   fn sorts_rules() {
      let places = [
         place(1, true, None, Some((0, 1 << 10))),
         place(2, false, Some(1), Some((0, 1 << 10))),
         place(3, false, Some(1), Some((1 << 10, 0))),
         place(4, false, Some(1), None),
         place(5, false, None, Some((1 << 11, 0))),
      ];
      let report = sort(&places);
      assert_eq!(report.categories.iter().map(|p| p.id).collect::<Vec<_>>(), [1]);
      assert_eq!(report.follows.iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
      assert_eq!(report.own.iter().map(|p| p.id).collect::<Vec<_>>(), [3, 5]);
   }

   #[test]
   fn writes_rules() {
      assert_eq!(rule_text((1 << 11, 1 << 10)), "allows Send Messages; denies View Channel");
      assert_eq!(rule_text((0, 0)), "no changes");
   }

   #[test]
   fn fits() {
      let text = "aaaa\nbbbb\ncccc\ndddd\neeee\nffff";
      assert_eq!(fit(text, 100), text);
      let cut = fit(text, 28);
      assert_eq!(cut, "aaaa\nbbbb\n…and 4 more lines");
   }
}
