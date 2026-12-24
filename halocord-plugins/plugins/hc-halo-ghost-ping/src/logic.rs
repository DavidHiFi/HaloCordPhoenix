//! Which new messages are pings worth keeping, and the notice a deleted one
//! gives, with no Sunbird calls, so it tests on the host.

use std::collections::{
   HashMap,
   VecDeque,
};

/// A kept ping: who sent it and the start of its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ping {
   pub author: String,
   pub text:   String,
}

/// What a new message carries that decides whether it is a ping.
pub struct Incoming<'a> {
   pub me:       u64,
   pub author:   Option<u64>,
   pub mentions: &'a [u64],
   /// Discord's `mention_everyone`: the message pings @everyone or @here.
   pub everyone: bool,
}

/// Whether `message` pings this account: it names it, or pings @everyone or
/// @here while `alert_everyone` is on. Never for this account's own messages.
#[must_use]
pub fn is_ping(message: &Incoming<'_>, alert_everyone: bool) -> bool {
   if message.author == Some(message.me) {
      return false;
   }
   message.mentions.contains(&message.me) || (alert_everyone && message.everyone)
}

/// The last pings seen, by message id, oldest dropped first past the cap.
#[derive(Default)]
pub struct Kept {
   order: VecDeque<u64>,
   pings: HashMap<u64, Ping>,
}

impl Kept {
   pub fn keep(&mut self, id: u64, ping: Ping, cap: usize) {
      if self.pings.insert(id, ping).is_none() {
         self.order.push_back(id);
      }
      while self.order.len() > cap.max(1) {
         if let Some(old) = self.order.pop_front() {
            self.pings.remove(&old);
         }
      }
   }

   /// The ping with `id`, forgotten as it is handed back.
   pub fn take(&mut self, id: u64) -> Option<Ping> {
      let ping = self.pings.remove(&id)?;
      self.order.retain(|kept| *kept != id);
      Some(ping)
   }

   #[cfg(test)]
   #[must_use]
   pub fn len(&self) -> usize {
      self.order.len()
   }

   #[cfg(test)]
   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.order.is_empty()
   }
}

/// The first `limit` characters of `text` on one line, with an ellipsis when cut.
#[must_use]
pub fn excerpt(text: &str, limit: usize) -> String {
   let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
   if flat.chars().count() <= limit {
      return flat;
   }
   let mut cut: String = flat.chars().take(limit).collect();
   cut.push('…');
   cut
}

/// The notice's title for a deleted ping from `author`.
#[must_use]
pub fn title(author: &str) -> String {
   format!("👻 Ghost ping from {author}")
}

/// The notice's body: the ping's text, or a note when it had none.
#[must_use]
pub fn body(ping: &Ping) -> String {
   if ping.text.is_empty() { "(no text, maybe a picture or a file)".to_owned() } else { ping.text.clone() }
}

#[cfg(test)]
mod tests {
   use super::*;

   const ME: u64 = 100;

   fn incoming(author: u64, mentions: &[u64], everyone: bool) -> Incoming<'_> {
      Incoming { me: ME, author: Some(author), mentions, everyone }
   }

   #[test]
   fn pings_name_me_or_everyone() {
      assert!(is_ping(&incoming(7, &[ME], false), false));
      assert!(is_ping(&incoming(7, &[3, ME], false), true));
      assert!(is_ping(&incoming(7, &[], true), true));
      assert!(!is_ping(&incoming(7, &[], true), false));
      assert!(!is_ping(&incoming(7, &[3], false), true));
   }

   #[test]
   fn own_messages_never_count() {
      assert!(!is_ping(&incoming(ME, &[ME], true), true));
   }

   #[test]
   fn keeps_the_newest_up_to_the_cap() {
      let mut kept = Kept::default();
      for id in 1..=5 {
         kept.keep(id, Ping { author: format!("p{id}"), text: String::new() }, 3);
      }
      assert_eq!(kept.len(), 3);
      assert!(kept.take(1).is_none());
      assert!(kept.take(2).is_none());
      assert_eq!(kept.take(5).map(|ping| ping.author), Some("p5".to_owned()));
      assert!(kept.take(5).is_none());
      assert_eq!(kept.len(), 2);
   }

   #[test]
   fn keeping_the_same_id_twice_holds_one() {
      let mut kept = Kept::default();
      kept.keep(9, Ping { author: "a".to_owned(), text: "one".to_owned() }, 10);
      kept.keep(9, Ping { author: "a".to_owned(), text: "two".to_owned() }, 10);
      assert_eq!(kept.len(), 1);
      assert_eq!(kept.take(9).map(|ping| ping.text), Some("two".to_owned()));
      assert!(kept.is_empty());
   }

   #[test]
   fn excerpts_cut_by_characters() {
      assert_eq!(excerpt("hi  there\nyou", 80), "hi there you");
      assert_eq!(excerpt("ééééé", 3), "ééé…");
      assert_eq!(excerpt("abc", 3), "abc");
   }

   #[test]
   fn notice_words() {
      assert_eq!(title("Sam"), "👻 Ghost ping from Sam");
      assert_eq!(body(&Ping { author: "Sam".to_owned(), text: String::new() }), "(no text, maybe a picture or a file)");
   }
}
