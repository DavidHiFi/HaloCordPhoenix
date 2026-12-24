//! Pure parts of Implicit Relationships, tested on the host.

use std::collections::HashSet;

/// Someone you talk to without being friends, blocked or pending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Implicit {
   pub id:   String,
   /// Discord's communication rank, 0 the closest, when its affinity list had them.
   pub rank: Option<u64>,
}

/// Joins the affinity list (closest first) with DM partners (newest first), skipping anyone with
/// a relationship or already listed, and keeps at most `limit`. Sorting by affinity puts everyone
/// with a rank first, by rank; else affinity rows keep their order and DM partners follow.
pub fn merge(
   affinity: Vec<Implicit>,
   dms: Vec<String>,
   related: &HashSet<String>,
   by_affinity: bool,
   limit: usize,
) -> Vec<Implicit> {
   let mut seen = HashSet::new();
   let mut out: Vec<Implicit> = affinity
      .into_iter()
      .chain(dms.into_iter().map(|id| Implicit { id, rank: None }))
      .filter(|person| !related.contains(&person.id) && seen.insert(person.id.clone()))
      .collect();
   if by_affinity {
      out.sort_by_key(|person| person.rank.unwrap_or(u64::MAX));
   }
   out.truncate(limit);
   out
}

/// "Name (@username)" or just the username, for a row.
pub fn label(username: Option<&str>, global: Option<&str>, id: &str) -> String {
   match (global.filter(|g| !g.is_empty()), username.filter(|u| !u.is_empty())) {
      (Some(global), Some(user)) if global != user => format!("{global} (@{user})"),
      (_, Some(user)) => format!("@{user}"),
      (Some(global), None) => global.to_owned(),
      (None, None) => format!("Unknown user {id}"),
   }
}

/// A command name Discord accepts: 1 to 32 of lowercase letters, digits, - and _.
pub fn command_name(raw: &str) -> Option<String> {
   let name = raw.trim().trim_start_matches('/').to_lowercase();
   let ok = (1..=32).contains(&name.chars().count())
      && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
   ok.then_some(name)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn person(id: &str, rank: Option<u64>) -> Implicit {
      Implicit {
         id: id.to_owned(),
         rank,
      }
   }

   #[test]
   fn skips_friends_and_repeats() {
      let related: HashSet<String> = ["2".to_owned()].into();
      let got = merge(
         vec![person("1", Some(3)), person("2", Some(0))],
         vec!["1".to_owned(), "4".to_owned()],
         &related,
         false,
         10,
      );
      assert_eq!(got, vec![person("1", Some(3)), person("4", None)]);
   }

   #[test]
   fn sorts_by_rank_and_caps() {
      let got = merge(
         vec![person("1", Some(5)), person("2", Some(1))],
         vec!["3".to_owned()],
         &HashSet::new(),
         true,
         2,
      );
      assert_eq!(got, vec![person("2", Some(1)), person("1", Some(5))]);
   }

   #[test]
   fn labels() {
      assert_eq!(label(Some("ann"), Some("Ann"), "1"), "Ann (@ann)");
      assert_eq!(label(Some("ann"), None, "1"), "@ann");
      assert_eq!(label(None, None, "7"), "Unknown user 7");
   }

   #[test]
   fn command_names() {
      assert_eq!(command_name(" /Implicit "), Some("implicit".to_owned()));
      assert_eq!(command_name("two words"), None);
      assert_eq!(command_name(""), None);
   }
}
