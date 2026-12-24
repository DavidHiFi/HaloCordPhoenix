//! Pure parts of I Remember You, tested on the host.

/// One person kept in a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
   pub id:    u64,
   pub name:  String,
   pub owner: bool,
   /// When they were last seen, in Unix milliseconds.
   pub seen:  u64,
}

/// Everyone kept for one server, or for direct messages when `id` is 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
   pub id:     u64,
   pub name:   String,
   pub people: Vec<Person>,
}

impl Group {
   /// Adds `person`, or refreshes them: a new name wins, the owner mark sticks and the newest
   /// time is kept.
   pub fn merge(&mut self, person: Person) {
      match self.people.iter_mut().find(|old| old.id == person.id) {
         Some(old) => {
            if !person.name.is_empty() {
               old.name = person.name;
            }
            old.owner |= person.owner;
            old.seen = old.seen.max(person.seen);
         },
         None => self.people.push(person),
      }
   }

   /// The storage key for this group.
   pub fn key(&self) -> String {
      key(self.id)
   }

   /// The group as compact JSON: `{"name":..,"people":[[id,name,owner,seen],..]}`.
   pub fn to_json(&self) -> String {
      let people: Vec<String> = self
         .people
         .iter()
         .map(|p| format!("[\"{}\",{},{},{}]", p.id, quote(&p.name), u8::from(p.owner), p.seen))
         .collect();
      format!("{{\"name\":{},\"people\":[{}]}}", quote(&self.name), people.join(","))
   }
}

/// The storage key for group `id`.
pub fn key(id: u64) -> String {
   format!("group:{id}")
}

/// The group id in a storage key, if it is one.
pub fn group_id(key: &str) -> Option<u64> {
   key.strip_prefix("group:")?.parse().ok()
}

/// `text` as a JSON string.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The name shown for a person: their display name, else username, else the id.
pub fn label(global: Option<&str>, username: Option<&str>, id: u64) -> String {
   global
      .filter(|s| !s.trim().is_empty())
      .or(username.filter(|s| !s.trim().is_empty()))
      .map_or_else(|| id.to_string(), str::to_owned)
}

/// Groups biggest first, then by name; people by name.
pub fn sort(groups: &mut [Group]) {
   for group in groups.iter_mut() {
      group.people.sort_by_key(|p| p.name.to_lowercase());
   }
   groups.sort_by(|a, b| {
      let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
      b.people.len().cmp(&a.people.len()).then_with(by_name)
   });
}

/// The whole list as plain text, for copying somewhere safe.
pub fn export(groups: &[Group]) -> String {
   let mut out = String::new();
   for group in groups {
      out.push_str(&format!("{} ({})\n", group.name, group.people.len()));
      for p in &group.people {
         let owner = if p.owner { ", owner" } else { "" };
         out.push_str(&format!("  {} ({}{owner})\n", p.name, p.id));
      }
   }
   out
}

/// The heading over the page.
pub fn heading(groups: &[Group]) -> String {
   let people: std::collections::HashSet<u64> =
      groups.iter().flat_map(|g| g.people.iter().map(|p| p.id)).collect();
   match (people.len(), groups.len()) {
      (0, _) => "Nobody saved yet".to_owned(),
      (1, 1) => "1 person in 1 place".to_owned(),
      (n, 1) => format!("{n} people in 1 place"),
      (1, g) => format!("1 person in {g} places"),
      (n, g) => format!("{n} people in {g} places"),
   }
}

/// A date like 2026-12-11 from Unix milliseconds.
pub fn date(ms: u64) -> String {
   let days = i64::try_from(ms / 86_400_000).unwrap_or(0);
   // Howard Hinnant's days-to-civil.
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!("{year:04}-{month:02}-{day:02}")
}

/// A slash command name Discord accepts, from what was typed in the setting.
pub fn command_name(raw: &str) -> Option<String> {
   let name = raw.trim().trim_start_matches('/').to_lowercase();
   let ok = (1..=32).contains(&name.chars().count())
      && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
   ok.then_some(name)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn person(id: u64, name: &str, owner: bool, seen: u64) -> Person {
      Person {
         id,
         name: name.to_owned(),
         owner,
         seen,
      }
   }

   #[test]
   fn merges() {
      let mut group = Group::default();
      group.merge(person(1, "Ann", true, 5));
      group.merge(person(1, "Annie", false, 3));
      group.merge(person(2, "", false, 9));
      assert_eq!(group.people, vec![person(1, "Annie", true, 5), person(2, "", false, 9)]);
   }

   #[test]
   fn json_and_keys() {
      let group = Group {
         id:     7,
         name:   "A \"quoted\"\nname".to_owned(),
         people: vec![person(11, "Bo\\b", true, 42)],
      };
      assert_eq!(
         group.to_json(),
         r#"{"name":"A \"quoted\"\nname","people":[["11","Bo\\b",1,42]]}"#
      );
      assert_eq!(group_id(&group.key()), Some(7));
      assert_eq!(group_id("other"), None);
   }

   #[test]
   fn text_out() {
      let mut groups = vec![
         Group {
            id:     0,
            name:   "Direct messages".to_owned(),
            people: vec![person(3, "cat", false, 0)],
         },
         Group {
            id:     5,
            name:   "Den".to_owned(),
            people: vec![person(4, "zed", true, 0), person(3, "Cat", false, 0)],
         },
      ];
      sort(&mut groups);
      assert_eq!(groups[0].name, "Den");
      let text = export(&groups);
      assert_eq!(text, "Den (2)\n  Cat (3)\n  zed (4, owner)\nDirect messages (1)\n  cat (3)\n");
      assert_eq!(heading(&groups), "2 people in 2 places");
      assert_eq!(heading(&[]), "Nobody saved yet");
   }

   #[test]
   fn names_and_dates() {
      assert_eq!(label(Some(" "), Some("user"), 9), "user");
      assert_eq!(label(None, None, 9), "9");
      assert_eq!(date(0), "1970-01-01");
      assert_eq!(date(1_796_947_200_000), "2026-12-11");
   }
}
