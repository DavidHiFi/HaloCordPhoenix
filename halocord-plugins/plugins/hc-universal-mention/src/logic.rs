//! Picks and orders the people `/mention` offers, with no Sunbird calls so it tests on the host.

/// Discord lists at most this many suggestions.
pub const MAX_SUGGESTIONS: usize = 25;

/// One person the cache knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
   pub id:       u64,
   pub username: String,
   pub global:   Option<String>,
   pub nick:     Option<String>,
}

impl Person {
   /// The name chat shows: server nickname, then display name, then username.
   pub fn shown(&self) -> &str {
      self
         .nick
         .as_deref()
         .filter(|nick| !nick.is_empty())
         .or_else(|| self.global.as_deref().filter(|global| !global.is_empty()))
         .unwrap_or(&self.username)
   }

   /// What the suggestion list shows: the shown name with the username after it.
   pub fn label(&self) -> String {
      let shown = self.shown();
      if shown == self.username {
         self.username.clone()
      } else {
         format!("{shown} ({})", self.username)
      }
   }

   /// How well `typed` (already lowercase) fits, lower is better; `None` when it does not.
   fn rank(&self, typed: &str) -> Option<u8> {
      if typed.is_empty() {
         return Some(3);
      }
      let names = [Some(self.username.as_str()), self.global.as_deref(), self.nick.as_deref()];
      let names = names.iter().flatten().map(|name| name.to_lowercase());
      let mut best = None;
      for name in names {
         let rank = if name == typed {
            0
         } else if name.starts_with(typed) {
            1
         } else if name.contains(typed) {
            2
         } else {
            continue;
         };
         best = Some(best.map_or(rank, |best: u8| best.min(rank)));
      }
      best
   }
}

/// The people that fit `typed`, best first, each once, at most `MAX_SUGGESTIONS`.
pub fn pick(people: Vec<Person>, typed: &str) -> Vec<Person> {
   let typed = typed.trim().trim_start_matches('@').to_lowercase();
   let mut ranked: Vec<(u8, Person)> = people
      .into_iter()
      .filter_map(|person| person.rank(&typed).map(|rank| (rank, person)))
      .collect();
   ranked.sort_by(|(a_rank, a), (b_rank, b)| {
      a_rank
         .cmp(b_rank)
         .then_with(|| a.shown().to_lowercase().cmp(&b.shown().to_lowercase()))
         .then_with(|| a.id.cmp(&b.id))
   });
   ranked.dedup_by_key(|(_, person)| person.id);
   ranked.into_iter().take(MAX_SUGGESTIONS).map(|(_, person)| person).collect()
}

/// The id in a value the option was given: a picked id, a typed `<@id>` or `<@!id>`.
pub fn user_id(value: &str) -> Option<u64> {
   let value = value.trim();
   let inner = value
      .strip_prefix("<@")
      .and_then(|rest| rest.strip_suffix('>'))
      .map_or(value, |rest| rest.trim_start_matches('!'));
   inner.parse::<u64>().ok().filter(|id| *id > 0)
}

/// The mention text typed into the message box.
pub fn mention(id: u64, space: bool) -> String {
   if space { format!("<@{id}> ") } else { format!("<@{id}>") }
}

/// A snowflake as the cache keys it: zero-padded to 20 digits.
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

/// A command name Discord takes: lowercase letters, digits, `-` and `_`, 1 to 32 characters.
pub fn command_name(wanted: &str) -> Option<String> {
   let name = wanted.trim().trim_start_matches('/').to_lowercase();
   let fits = (1..=32).contains(&name.chars().count())
      && name.chars().all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_');
   fits.then_some(name)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn person(id: u64, username: &str, global: Option<&str>, nick: Option<&str>) -> Person {
      Person {
         id,
         username: username.to_owned(),
         global: global.map(str::to_owned),
         nick: nick.map(str::to_owned),
      }
   }

   #[test]
   fn exact_then_prefix_then_contains() {
      let people = vec![
         person(1, "xalex", None, None),
         person(2, "alexander", None, None),
         person(3, "alex", None, None),
         person(4, "bob", None, None),
      ];
      let ids: Vec<u64> = pick(people, "Alex").iter().map(|p| p.id).collect();
      assert_eq!(ids, [3, 2, 1]);
   }

   #[test]
   fn matches_display_name_and_nick() {
      let people = vec![
         person(1, "user1", Some("Sunny"), None),
         person(2, "user2", None, Some("sunflower")),
         person(3, "user3", None, None),
      ];
      let ids: Vec<u64> = pick(people, "@sun").iter().map(|p| p.id).collect();
      assert_eq!(ids, [2, 1]);
   }

   #[test]
   fn empty_typed_lists_everyone_capped() {
      let people = (1..=40).map(|id| person(id, &format!("u{id:02}"), None, None)).collect();
      let picked = pick(people, "");
      assert_eq!(picked.len(), MAX_SUGGESTIONS);
      assert_eq!(picked[0].id, 1);
   }

   #[test]
   fn duplicates_once() {
      let people = vec![person(7, "same", None, None), person(7, "same", None, Some("nick"))];
      assert_eq!(pick(people, "same").len(), 1);
   }

   #[test]
   fn labels() {
      assert_eq!(person(1, "kit", None, None).label(), "kit");
      assert_eq!(person(1, "kit", Some("Kitty"), None).label(), "Kitty (kit)");
      assert_eq!(person(1, "kit", Some("Kitty"), Some("K")).label(), "K (kit)");
      assert_eq!(person(1, "kit", Some(""), None).label(), "kit");
   }

   #[test]
   fn ids_from_values() {
      assert_eq!(user_id("123456789012345678"), Some(123_456_789_012_345_678));
      assert_eq!(user_id("<@42>"), Some(42));
      assert_eq!(user_id("<@!42>"), Some(42));
      assert_eq!(user_id("bob"), None);
      assert_eq!(user_id("0"), None);
   }

   #[test]
   fn mention_text_and_keys() {
      assert_eq!(mention(42, true), "<@42> ");
      assert_eq!(mention(42, false), "<@42>");
      assert_eq!(key(42), "00000000000000000042");
   }

   #[test]
   fn command_names() {
      assert_eq!(command_name("/Mention"), Some("mention".to_owned()));
      assert_eq!(command_name("ping-any_1"), Some("ping-any_1".to_owned()));
      assert_eq!(command_name("two words"), None);
      assert_eq!(command_name(""), None);
      assert_eq!(command_name(&"a".repeat(33)), None);
   }
}
