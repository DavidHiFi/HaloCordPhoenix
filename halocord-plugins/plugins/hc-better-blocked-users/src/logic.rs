//! The blocked list and its search, kept free of host calls so they test on the host.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
   pub id:       u64,
   /// Display name, or the username when they set none.
   pub name:     String,
   pub username: String,
}

/// Everyone whose name, username or ID holds `query`, ignoring case, sorted by name.
pub fn search(people: &[Person], query: &str) -> Vec<Person> {
   let query = query.trim().to_lowercase();
   let mut found: Vec<Person> = people
      .iter()
      .filter(|person| {
         query.is_empty()
            || person.name.to_lowercase().contains(&query)
            || person.username.to_lowercase().contains(&query)
            || person.id.to_string().contains(&query)
      })
      .cloned()
      .collect();
   found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
   found
}

/// "3 blocked", or "2 of 3 blocked" while searching.
pub fn count(found: usize, total: usize) -> String {
   if found == total {
      format!("{total} blocked")
   } else {
      format!("{found} of {total} blocked")
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn person(id: u64, name: &str, username: &str) -> Person {
      Person { id, name: name.to_owned(), username: username.to_owned() }
   }

   #[test]
   fn searches_names_usernames_and_ids() {
      let people = [person(30, "zed", "zz"), person(12, "Amy", "amy_b"), person(45, "bo", "bobby")];
      let names = |found: Vec<Person>| found.into_iter().map(|p| p.name).collect::<Vec<_>>();
      assert_eq!(names(search(&people, "")), ["Amy", "bo", "zed"]);
      assert_eq!(names(search(&people, "BOB")), ["bo"]);
      assert_eq!(names(search(&people, " 12 ")), ["Amy"]);
      assert!(search(&people, "nobody").is_empty());
      assert_eq!(count(1, 3), "1 of 3 blocked");
      assert_eq!(count(3, 3), "3 blocked");
   }
}
