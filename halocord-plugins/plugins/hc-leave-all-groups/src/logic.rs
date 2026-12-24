//! Picks which group DMs to leave.

/// A group DM's channel type.
pub const GROUP_DM: u64 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
   pub id:    u64,
   pub owner: Option<u64>,
   pub name:  String,
}

/// The groups to leave, keeping the ones you own when asked and any id on the keep list.
#[must_use]
pub fn pick(groups: Vec<Group>, me: Option<u64>, keep_owned: bool, keep: &[u64]) -> Vec<Group> {
   groups
      .into_iter()
      .filter(|group| !(keep_owned && me.is_some() && group.owner == me))
      .filter(|group| !keep.contains(&group.id))
      .collect()
}

/// Ids from a setting: digits split by anything else.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   text.split(|c: char| !c.is_ascii_digit())
      .filter_map(|part| part.parse().ok())
      .collect()
}

#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   if count == 1 {
      format!("1 {word}")
   } else {
      format!("{count} {word}s")
   }
}

/// A few group names for the question, then how many more.
#[must_use]
pub fn preview(groups: &[Group], shown: usize) -> String {
   let mut names = groups
      .iter()
      .take(shown)
      .map(|group| if group.name.is_empty() { format!("Group {}", group.id) } else { group.name.clone() })
      .collect::<Vec<_>>();
   if groups.len() > shown {
      names.push(format!("and {} more", groups.len() - shown));
   }
   names.join(", ")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn group(id: u64, owner: u64, name: &str) -> Group {
      Group { id, owner: Some(owner), name: name.to_owned() }
   }

   #[test]
   fn picks() {
      let all = vec![group(1, 9, "Mine"), group(2, 5, "Theirs"), group(3, 5, "")];
      assert_eq!(pick(all.clone(), Some(9), true, &[]).len(), 2);
      assert_eq!(pick(all.clone(), Some(9), false, &[]).len(), 3);
      assert_eq!(pick(all.clone(), None, true, &[]).len(), 3);
      assert_eq!(pick(all, Some(9), false, &[2, 3]), vec![group(1, 9, "Mine")]);
   }

   #[test]
   fn text() {
      assert_eq!(ids("12, 34\n56 x"), vec![12, 34, 56]);
      let all = vec![group(1, 9, "Mine"), group(2, 5, "Theirs"), group(3, 5, "")];
      assert_eq!(preview(&all, 2), "Mine, Theirs, and 1 more");
      assert_eq!(preview(&all[2..], 2), "Group 3");
      assert_eq!(plural(1, "group"), "1 group");
   }
}
