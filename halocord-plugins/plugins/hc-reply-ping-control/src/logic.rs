/// What to do with your own mention on a reply to one of your messages.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
   Leave,
   Add,
   Remove,
}

/// Ids from a comma or space separated setting.
pub fn has_id(setting: &str, id: u64) -> bool {
   setting
      .split(|ch: char| ch == ',' || ch.is_whitespace())
      .any(|entry| entry.trim().parse() == Ok(id))
}

/// The original's rules: the never list wins, then the always list or "always ping", else no ping.
/// Replies from yourself and replies to someone else are left as Discord sent them.
pub fn decide(
   me: u64,
   author: u64,
   replied_to: Option<u64>,
   always: bool,
   whitelist: &str,
   blacklist: &str,
) -> Action {
   if author == me || replied_to != Some(me) {
      return Action::Leave;
   }
   if has_id(blacklist, author) {
      return Action::Remove;
   }
   if always || has_id(whitelist, author) {
      Action::Add
   } else {
      Action::Remove
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Action,
      decide,
   };

   #[test]
   fn only_replies_to_me() {
      assert_eq!(decide(1, 1, Some(1), true, "", ""), Action::Leave);
      assert_eq!(decide(1, 2, Some(3), true, "", ""), Action::Leave);
      assert_eq!(decide(1, 2, None, true, "", ""), Action::Leave);
   }

   #[test]
   fn rules() {
      assert_eq!(decide(1, 2, Some(1), false, "", ""), Action::Remove);
      assert_eq!(decide(1, 2, Some(1), true, "", ""), Action::Add);
      assert_eq!(decide(1, 2, Some(1), false, "5, 2", ""), Action::Add);
      assert_eq!(decide(1, 2, Some(1), true, "2", "2"), Action::Remove);
   }
}
