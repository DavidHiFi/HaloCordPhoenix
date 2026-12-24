//! Names and counts for the mutual group DM page.

/// A group DM's name: its own, else the other members' names joined, else a stand-in.
pub fn group_name(own: Option<&str>, members: &[String]) -> String {
   match own.map(str::trim).filter(|name| !name.is_empty()) {
      Some(name) => name.to_owned(),
      None if members.is_empty() => "Unnamed group".to_owned(),
      None => members.join(", "),
   }
}

/// "No mutual groups", "1 mutual group" or "3 mutual groups".
pub fn heading(count: usize) -> String {
   match count {
      0 => "No mutual groups".to_owned(),
      1 => "1 mutual group".to_owned(),
      n => format!("{n} mutual groups"),
   }
}

/// Members in a group, counting you: `recipients` lists only the others.
pub fn members_line(recipients: usize) -> String {
   format!("{} members", recipients + 1)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names() {
      assert_eq!(group_name(Some(" Crew "), &[]), "Crew");
      assert_eq!(group_name(Some(""), &["amy".to_owned(), "bo".to_owned()]), "amy, bo");
      assert_eq!(group_name(None, &[]), "Unnamed group");
   }

   #[test]
   fn counts() {
      assert_eq!(heading(0), "No mutual groups");
      assert_eq!(heading(1), "1 mutual group");
      assert_eq!(heading(4), "4 mutual groups");
      assert_eq!(members_line(2), "3 members");
   }
}
