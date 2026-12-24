//! Which reactions count and how a batch of them reads, with no Sunbird calls,
//! so it tests on the host.

/// Whether a reaction by `user` on a message by `author` is reported.
#[must_use]
pub fn wanted(me: u64, user: u64, author: Option<u64>, ignore_self: bool) -> bool {
   author == Some(me) && !(ignore_self && user == me)
}

/// One reacting person: shown name and avatar picture, when the event had them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
   pub name:   String,
   pub avatar: Option<String>,
}

/// Reactions gathered until the delay runs out, grouped by lower-case emoji name
/// in the order they first came.
#[derive(Default)]
pub struct Batch(Vec<(String, Vec<Who>)>);

impl Batch {
   pub fn add(&mut self, emoji: &str, who: Who) {
      let emoji = emoji.to_lowercase();
      match self.0.iter_mut().find(|(name, _)| *name == emoji) {
         Some((_, users)) => users.push(who),
         None => self.0.push((emoji, vec![who])),
      }
   }

   /// One banner per emoji: its body and the first reactor's avatar.
   pub fn drain(&mut self) -> Vec<(String, Option<String>)> {
      self
         .0
         .drain(..)
         .map(|(emoji, users)| {
            let body = if users.len() > 1 {
               format!("You received {} reactions of {emoji}", users.len())
            } else {
               format!("{} reacted with {emoji} to your message", users[0].name)
            };
            (body, users[0].avatar.clone())
         })
         .collect()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn who(name: &str) -> Who {
      Who {
         name:   name.to_owned(),
         avatar: None,
      }
   }

   #[test]
   fn only_my_messages() {
      assert!(wanted(1, 2, Some(1), true));
      assert!(!wanted(1, 2, Some(3), true));
      assert!(!wanted(1, 2, None, true));
      assert!(!wanted(1, 1, Some(1), true));
      assert!(wanted(1, 1, Some(1), false));
   }

   #[test]
   fn groups_by_emoji() {
      let mut batch = Batch::default();
      batch.add("Fire", who("ann"));
      batch.add("👍", who("bob"));
      batch.add("fire", who("cat"));
      assert_eq!(batch.drain(), vec![
         ("You received 2 reactions of fire".to_owned(), None),
         ("bob reacted with 👍 to your message".to_owned(), None),
      ]);
      assert!(batch.drain().is_empty());
   }
}
