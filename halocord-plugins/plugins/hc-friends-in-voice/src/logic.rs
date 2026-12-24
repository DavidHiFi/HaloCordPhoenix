//! Plain parts of Friends In Voice: who is listed, in what order, and the words on each row.

/// See the channel.
pub const VIEW_CHANNEL: u64 = 1 << 10;
/// Join the channel.
pub const CONNECT: u64 = 1 << 20;

/// Whether you can reach a channel someone sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
   Open,
   /// No View Channel: known only because the server sent it anyway.
   Hidden,
   /// Visible, but no Connect.
   Locked,
}

/// What `permissions` allow, open when they are not known yet or the seat is a call.
pub fn access(permissions: Option<u64>) -> Access {
   match permissions {
      Some(bits) if bits & VIEW_CHANNEL == 0 => Access::Hidden,
      Some(bits) if bits & CONNECT == 0 => Access::Locked,
      _ => Access::Open,
   }
}

/// Where someone sits: server 0 is a DM or group call.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
   pub guild:   u64,
   pub channel: u64,
   pub room:    String,
   pub place:   String,
   pub access:  Access,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
   pub user:    u64,
   pub name:    String,
   pub watched: bool,
   pub spot:    Option<Spot>,
}

/// In a channel first, then watched people, then by name.
pub fn sort(list: &mut [Entry]) {
   list.sort_by_cached_key(|entry| (entry.spot.is_none(), !entry.watched, entry.name.to_lowercase()));
}

/// Who is listed: everyone watched, and friends in a channel when `all_friends` is on. Calls go
/// when `calls` is off.
pub fn listed(watched: bool, friend: bool, in_call: bool, seated: bool, all_friends: bool, calls: bool) -> bool {
   if seated && in_call && !calls {
      return false;
   }
   watched || (all_friends && friend && seated)
}

/// The name line, with a star on watched people.
pub fn title(entry: &Entry) -> String {
   if entry.watched { format!("\u{2605} {}", entry.name) } else { entry.name.clone() }
}

/// The where line: "Server — channel", "Direct messages — Call", or not in voice, then the lock.
pub fn place(entry: &Entry) -> String {
   let Some(spot) = &entry.spot else {
      return "Not in a voice channel".to_owned();
   };
   let at = if spot.place.is_empty() { spot.room.clone() } else { format!("{} \u{2014} {}", spot.place, spot.room) };
   match spot.access {
      Access::Open => at,
      Access::Hidden => format!("{at}  \u{1F512} Hidden"),
      Access::Locked => format!("{at}  \u{1F512} Locked"),
   }
}

/// The header button's label, which Discord shows as its tooltip.
pub fn tooltip(in_voice: usize) -> String {
   if in_voice > 0 { format!("Friends in voice ({in_voice})") } else { "Friends in voice".to_owned() }
}

/// Saved watch list, one id per comma.
pub fn ids(text: &str) -> Vec<u64> {
   let mut list: Vec<u64> = text.split(',').filter_map(|id| id.trim().parse().ok()).filter(|id| *id > 0).collect();
   list.sort_unstable();
   list.dedup();
   list
}

pub fn join_ids(list: &[u64]) -> String {
   list.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn entry(name: &str, watched: bool, seated: bool) -> Entry {
      Entry {
         user: 1,
         name: name.into(),
         watched,
         spot: seated.then(|| Spot { guild: 2, channel: 3, room: "General".into(), place: "Friends".into(), access: Access::Open }),
      }
   }

   #[test]
   fn access_reads_bits() {
      assert_eq!(access(None), Access::Open);
      assert_eq!(access(Some(VIEW_CHANNEL | CONNECT)), Access::Open);
      assert_eq!(access(Some(CONNECT)), Access::Hidden);
      assert_eq!(access(Some(VIEW_CHANNEL)), Access::Locked);
   }

   #[test]
   fn order_and_filter() {
      let mut list = vec![entry("zed", false, true), entry("amy", true, false), entry("bob", true, true), entry("al", false, true)];
      sort(&mut list);
      let names: Vec<&str> = list.iter().map(|entry| entry.name.as_str()).collect();
      assert_eq!(names, ["bob", "al", "zed", "amy"]);
      assert!(listed(true, false, false, false, false, true));
      assert!(listed(false, true, false, true, true, true));
      assert!(!listed(false, true, false, true, false, true));
      assert!(!listed(false, true, false, false, true, true));
      assert!(!listed(true, true, true, true, true, false));
   }

   #[test]
   fn words() {
      let mut seated = entry("bob", true, true);
      assert_eq!(title(&seated), "\u{2605} bob");
      assert_eq!(place(&seated), "Friends \u{2014} General");
      seated.spot.as_mut().unwrap().access = Access::Locked;
      assert!(place(&seated).ends_with("Locked"));
      assert_eq!(place(&entry("amy", false, false)), "Not in a voice channel");
      assert_eq!(tooltip(0), "Friends in voice");
      assert_eq!(tooltip(2), "Friends in voice (2)");
      assert_eq!(ids(" 5, 3,5,x"), vec![3, 5]);
      assert_eq!(join_ids(&[3, 5]), "3,5");
   }
}
