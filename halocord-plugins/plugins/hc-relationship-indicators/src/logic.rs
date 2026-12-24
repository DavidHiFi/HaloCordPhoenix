//! Who is a friend and who is blocked, from Discord's relationship objects.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tie {
   Friend,
   Blocked,
}

impl Tie {
   /// Discord's relationship `type`: 1 is a friend and 2 is blocked. Requests and the rest
   /// draw nothing.
   pub fn from_type(kind: u64) -> Option<Tie> {
      match kind {
         1 => Some(Tie::Friend),
         2 => Some(Tie::Blocked),
         _ => None,
      }
   }
}

/// Who `id` is to the account, keeping the map in step with an add, update or removal.
pub fn apply(ties: &mut HashMap<u64, Tie>, id: u64, kind: Option<u64>) {
   match kind.and_then(Tie::from_type) {
      Some(tie) => {
         ties.insert(id, tie);
      },
      None => {
         ties.remove(&id);
      },
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn types() {
      assert_eq!(Tie::from_type(1), Some(Tie::Friend));
      assert_eq!(Tie::from_type(2), Some(Tie::Blocked));
      assert_eq!(Tie::from_type(3), None);
      assert_eq!(Tie::from_type(4), None);
   }

   #[test]
   fn add_and_remove() {
      let mut ties = HashMap::new();
      apply(&mut ties, 10, Some(1));
      apply(&mut ties, 20, Some(2));
      apply(&mut ties, 30, Some(3));
      assert_eq!(ties.len(), 2);
      apply(&mut ties, 10, Some(2));
      assert_eq!(ties.get(&10), Some(&Tie::Blocked));
      apply(&mut ties, 20, None);
      assert_eq!(ties.get(&20), None);
   }
}
