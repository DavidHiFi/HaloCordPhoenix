//! Who a join message is about and what it says, with no Sunbird calls.

/// The ids in a comma or space separated list.
#[must_use]
pub fn ids(list: &str) -> Vec<u64> {
   list
      .split([',', ' '])
      .filter_map(|part| part.trim().parse().ok())
      .collect()
}

/// Whether a join by `friend` should be announced: never when ignored, and only
/// when listed if the allow list has anyone on it.
#[must_use]
pub fn allowed(friend: u64, allow: &[u64], ignore: &[u64]) -> bool {
   !ignore.contains(&friend) && (allow.is_empty() || allow.contains(&friend))
}

/// "a", "a and b", "a, b and c".
#[must_use]
pub fn human_join(items: &[String]) -> String {
   let mut out = String::new();
   for (index, item) in items.iter().enumerate() {
      out.push_str(item);
      let left = items.len() - index;
      if left > 2 {
         out.push_str(", ");
      } else if left > 1 {
         out.push_str(" and ");
      }
   }
   out
}

#[derive(Clone, Copy)]
pub struct Shown {
   pub members: bool,
   pub count:   bool,
}

/// The message for a friend joining `channel` with `others` already there.
#[must_use]
pub fn text(channel: u64, others: &[u64], shown: Shown) -> String {
   let mut out = format!("Joined voice channel <#{channel}>");
   if !shown.members && !shown.count {
      return out;
   }
   let count = others.len();
   if count == 0 {
      out.push_str(", nobody else is in the voice channel");
      return out;
   }
   if shown.count {
      let plural = if count == 1 { "" } else { "s" };
      out.push_str(&format!(" with {count} other member{plural}"));
   }
   if shown.members {
      out.push_str(if shown.count { ", " } else { " with " });
      let mentions: Vec<String> = others.iter().map(|user| format!("<@{user}>")).collect();
      out.push_str(&human_join(&mentions));
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_lists() {
      assert_eq!(ids("1, 2 3,,x"), vec![1, 2, 3]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn allow_and_ignore() {
      assert!(allowed(1, &[], &[]));
      assert!(!allowed(1, &[], &[1]));
      assert!(!allowed(1, &[2], &[]));
      assert!(allowed(2, &[2], &[]));
      assert!(!allowed(2, &[2], &[2]));
   }

   #[test]
   fn joins_like_people_talk() {
      let names = |list: &[&str]| {
         list
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
      };
      assert_eq!(human_join(&names(&[])), "");
      assert_eq!(human_join(&names(&["a"])), "a");
      assert_eq!(human_join(&names(&["a", "b"])), "a and b");
      assert_eq!(human_join(&names(&["a", "b", "c"])), "a, b and c");
   }

   #[test]
   fn writes_the_message() {
      let both = Shown {
         members: true,
         count:   true,
      };
      let members = Shown {
         members: true,
         count:   false,
      };
      let none = Shown {
         members: false,
         count:   false,
      };
      assert_eq!(text(5, &[], none), "Joined voice channel <#5>");
      assert_eq!(
         text(5, &[], members),
         "Joined voice channel <#5>, nobody else is in the voice channel"
      );
      assert_eq!(
         text(5, &[1, 2], members),
         "Joined voice channel <#5> with <@1> and <@2>"
      );
      assert_eq!(
         text(5, &[1], both),
         "Joined voice channel <#5> with 1 other member, <@1>"
      );
      assert_eq!(
         text(5, &[1, 2], Shown {
            members: false,
            count:   true,
         }),
         "Joined voice channel <#5> with 2 other members"
      );
   }
}
