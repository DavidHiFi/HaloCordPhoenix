//! What the account had last time, what it has now, and the notices the difference makes.

use std::collections::BTreeMap;

pub const FRIEND: u64 = 1;
pub const BLOCKED: u64 = 2;
pub const INCOMING: u64 = 3;
pub const OUTGOING: u64 = 4;

/// Something that can go away: its name and its picture's address, empty when it has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thing {
   pub name:    String,
   pub picture: String,
}

pub type Things = BTreeMap<u64, Thing>;

/// The four lists of one account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
   pub friends:  Things,
   pub requests: Things,
   pub guilds:   Things,
   pub groups:   Things,
}

/// Which kinds of removal to tell about.
#[derive(Clone, Copy)]
pub struct Wanted {
   pub friends:  bool,
   pub requests: bool,
   pub servers:  bool,
   pub groups:   bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
   pub text:    String,
   pub picture: String,
}

fn notice(text: String, thing: &Thing) -> Notice {
   Notice { text, picture: thing.picture.clone() }
}

/// What went away between `old` and `new`, in the original's order and words. `still` says whether
/// a person is now a friend, blocked or sent a request, where their old request was answered and
/// not taken back.
#[must_use]
pub fn offline(old: &Snapshot, new: &Snapshot, wanted: Wanted, still: impl Fn(u64) -> bool) -> Vec<Notice> {
   let gone = |old: &Things, new: &Things| {
      old.iter().filter(|(id, _)| !new.contains_key(id)).map(|(id, thing)| (*id, thing.clone())).collect::<Vec<_>>()
   };
   let mut out = Vec::new();
   if wanted.groups {
      for (_, group) in gone(&old.groups, &new.groups) {
         out.push(notice(format!("You are no longer in the group {}.", group.name), &group));
      }
   }
   if wanted.servers {
      for (_, guild) in gone(&old.guilds, &new.guilds) {
         out.push(notice(format!("You are no longer in the server {}.", guild.name), &guild));
      }
   }
   if wanted.friends {
      for (_, friend) in gone(&old.friends, &new.friends) {
         out.push(notice(format!("You are no longer friends with {}.", friend.name), &friend));
      }
   }
   if wanted.requests {
      for (id, person) in gone(&old.requests, &new.requests) {
         if !still(id) {
            out.push(notice(format!("Friend request from {} has been revoked.", person.name), &person));
         }
      }
   }
   out
}

/// A removal that just happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
   Friend,
   Request,
   Guild,
   Group,
}

#[must_use]
pub fn live(kind: Kind, thing: &Thing) -> Notice {
   let name = &thing.name;
   let text = match kind {
      Kind::Friend => format!("{name} removed you as a friend."),
      Kind::Request => format!("A friend request from {name} has been removed."),
      Kind::Guild => format!("You were removed from the server {name}."),
      Kind::Group => format!("You were removed from the group {name}."),
   };
   notice(text, thing)
}

/// The person, server or channel the account itself removes with a DELETE to `path`.
#[must_use]
pub fn own_removal(path: &str) -> Option<u64> {
   let path = path.split(['?', '#']).next().unwrap_or(path);
   ["/users/@me/relationships/", "/users/@me/guilds/", "/guilds/", "/channels/"]
      .iter()
      .find_map(|prefix| path.strip_prefix(prefix)?.parse().ok())
}

/// The picture's address on Discord's CDN, empty without a hash.
#[must_use]
pub fn picture(folder: &str, id: u64, hash: Option<&str>) -> String {
   hash.filter(|hash| !hash.is_empty()).map_or_else(String::new, |hash| {
      format!("https://cdn.discordapp.com/{folder}/{id}/{hash}.png?size=128")
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Wanted = Wanted { friends: true, requests: true, servers: true, groups: true };

   fn things(list: &[(u64, &str)]) -> Things {
      list.iter().map(|(id, name)| (*id, Thing { name: (*name).to_owned(), picture: String::new() })).collect()
   }

   fn texts(notices: &[Notice]) -> Vec<&str> {
      notices.iter().map(|notice| notice.text.as_str()).collect()
   }

   #[test]
   fn what_went_away_is_told_in_the_originals_words() {
      let old = Snapshot {
         friends:  things(&[(1, "ann"), (2, "bob")]),
         requests: things(&[(3, "cat"), (4, "dan")]),
         guilds:   things(&[(5, "Club")]),
         groups:   things(&[(6, "Trio")]),
      };
      let new = Snapshot { friends: things(&[(1, "ann"), (4, "dan")]), ..Snapshot::default() };
      // Dan's request became a friendship, so it was not revoked.
      assert_eq!(texts(&offline(&old, &new, ALL, |id| id == 4)), [
         "You are no longer in the group Trio.",
         "You are no longer in the server Club.",
         "You are no longer friends with bob.",
         "Friend request from cat has been revoked.",
      ]);
      let none = Wanted { friends: false, requests: false, servers: false, groups: false };
      assert!(offline(&old, &new, none, |_| false).is_empty());
      assert!(offline(&old, &old, ALL, |_| false).is_empty());
   }

   #[test]
   fn live_removals_read_like_the_original() {
      let ann = Thing { name: "ann".to_owned(), picture: String::new() };
      assert_eq!(live(Kind::Friend, &ann).text, "ann removed you as a friend.");
      assert_eq!(live(Kind::Request, &ann).text, "A friend request from ann has been removed.");
      assert_eq!(live(Kind::Guild, &ann).text, "You were removed from the server ann.");
      assert_eq!(live(Kind::Group, &ann).text, "You were removed from the group ann.");
   }

   #[test]
   fn own_removals_are_known_by_their_path() {
      assert_eq!(own_removal("/users/@me/relationships/7"), Some(7));
      assert_eq!(own_removal("/users/@me/guilds/8?lurking=false"), Some(8));
      assert_eq!(own_removal("/channels/9?silent=true"), Some(9));
      assert_eq!(own_removal("/channels/9/messages/10"), None);
   }

   #[test]
   fn pictures_need_a_hash() {
      assert_eq!(picture("icons", 5, Some("ab")), "https://cdn.discordapp.com/icons/5/ab.png?size=128");
      assert_eq!(picture("icons", 5, Some("")), "");
      assert_eq!(picture("icons", 5, None), "");
   }
}
