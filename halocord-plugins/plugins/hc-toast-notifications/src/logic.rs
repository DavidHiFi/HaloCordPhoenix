//! Which new messages get a banner and what it says, with no Sunbird calls,
//! so it tests on the host.

use std::{
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
   hash::Hash,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
   Dm,
   Group,
   Server,
}

impl Place {
   /// From a message's `channel_type`, or the guild id when that is missing.
   #[must_use]
   pub const fn of(channel_type: Option<u64>, guild: Option<u64>) -> Option<Self> {
      match (channel_type, guild) {
         (_, Some(_)) => Some(Self::Server),
         (Some(1), None) => Some(Self::Dm),
         (Some(3), None) => Some(Self::Group),
         _ => None,
      }
   }
}

/// How much of a channel you asked Discord to tell you about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
   All,
   Mentions,
   Nothing,
}

impl Level {
   /// A channel override of 3 inherits the server setting. A server with
   /// no saved notification level stays silent, as in the original plugin.
   #[must_use]
   pub const fn of(channel: Option<i64>, server: Option<i64>) -> Self {
      match channel {
         Some(0) => Self::All,
         Some(1) => Self::Mentions,
         Some(2) => Self::Nothing,
         // 3 means "as the server".
         _ => {
            match server {
               Some(0) => Self::All,
               Some(1 | 3) => Self::Mentions,
               _ => Self::Nothing,
            }
         },
      }
   }
}

pub struct Rules {
   pub dms:            bool,
   pub groups:         bool,
   pub ignore_bots:    bool,
   pub friends:        bool,
   pub respect_dnd:    bool,
   pub most:           u8,
   pub ignored_users:  HashSet<u64>,
   pub always_channel: HashSet<u64>,
}

pub struct Seen {
   pub me:      u64,
   pub author:  u64,
   pub channel: u64,
   pub place:   Option<Place>,
   pub bot:     bool,
   /// Whether you are reading this channel now.
   pub open:    bool,
}

/// What a message still needs before it gets a banner.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
   Skip,
   Show,
   /// Resolve a private channel's type from the client's channel data.
   ResolvePrivate,
   /// Show unless its DM or group is muted.
   UnlessMuted,
   /// Show for a friend when friends are on, else as your notification
   /// settings for the server say.
   AsServer,
}

/// What to do with a message, before anything is looked up.
#[must_use]
pub fn verdict(seen: &Seen, rules: &Rules) -> Verdict {
   if seen.author == seen.me || seen.open || rules.ignores(seen.author, seen.bot) {
      return Verdict::Skip;
   }
   let Some(place) = seen.place else {
      return if rules.dms || rules.groups || rules.always_channel.contains(&seen.channel) {
         Verdict::ResolvePrivate
      } else {
         Verdict::Skip
      };
   };
   if rules.always_channel.contains(&seen.channel) {
      return Verdict::Show;
   }
   match place {
      Place::Dm if rules.dms => Verdict::UnlessMuted,
      Place::Group if rules.groups => Verdict::UnlessMuted,
      Place::Server => Verdict::AsServer,
      Place::Dm | Place::Group => Verdict::Skip,
   }
}

impl Rules {
   pub fn ignores(&self, author: u64, bot: bool) -> bool {
      self.ignored_users.contains(&author) || (self.ignore_bots && bot)
   }
}

/// Whether a server message shows, going by your settings for its channel.
#[must_use]
pub fn server_wants(muted: bool, level: Level, mentioned: bool) -> bool {
   !muted && (level == Level::All || (level == Level::Mentions && mentioned))
}

/// Whether the text itself names you, which is what counts as a mention here.
pub fn mentions_user(content: &str, me: u64) -> bool {
   content.contains(&format!("<@{me}>")) || content.contains(&format!("<@!{me}>"))
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub enum Notice {
   Message(u64),
   Relationship(u64, u64),
}

const REPLAY_MS: u64 = 60_000;
const REPLAY_LIMIT: usize = 2_048;
const BURST_MS: u64 = 1_000;

#[derive(Default)]
pub struct Delivery {
   recent: HashSet<Notice>,
   order:  VecDeque<(u64, Notice)>,
   shown:  VecDeque<u64>,
}

impl Delivery {
   /// Claims an incoming event before any store reads or preview work.
   pub fn first(&mut self, notice: Notice, now: u64) -> bool {
      while let Some(&(time, oldest)) = self.order.front() {
         if now.saturating_sub(time) < REPLAY_MS {
            break;
         }
         self.order.pop_front();
         self.recent.remove(&oldest);
      }
      if !self.recent.insert(notice) {
         return false;
      }
      if self.order.len() == REPLAY_LIMIT
         && let Some((_, oldest)) = self.order.pop_front()
      {
         self.recent.remove(&oldest);
      }
      self.order.push_back((now, notice));
      true
   }

   pub fn room(&self, now: u64, max: u8) -> bool {
      self
         .shown
         .iter()
         .rev()
         .take_while(|time| now.saturating_sub(**time) < BURST_MS)
         .count()
         < usize::from(max)
   }

   pub fn relationship_removed(&mut self, user: u64) {
      self.recent.remove(&Notice::Relationship(user, 1));
      self.recent.remove(&Notice::Relationship(user, 3));
      self
         .order
         .retain(|(_, notice)| !matches!(notice, Notice::Relationship(id, _) if *id == user));
   }

   /// Automatic alerts share a short burst limit. Clicking the example is
   /// deliberate.
   pub fn allow(&mut self, now: u64, max: u8) -> bool {
      while self
         .shown
         .front()
         .is_some_and(|time| now.saturating_sub(*time) >= BURST_MS)
      {
         self.shown.pop_front();
      }
      if self.shown.len() >= usize::from(max) {
         return false;
      }
      self.shown.push_back(now);
      true
   }
}

/// Short-lived store answers, with a fixed bound for clients in large servers.
pub struct Cache<K, V> {
   values: HashMap<K, (u64, V)>,
}

impl<K: Eq + Hash, V> Default for Cache<K, V> {
   fn default() -> Self {
      Self {
         values: HashMap::new(),
      }
   }
}

impl<K: Eq + Hash, V> Cache<K, V> {
   pub fn get(&self, key: &K, now: u64) -> Option<&V> {
      let (until, value) = self.values.get(key)?;
      (*until > now).then_some(value)
   }

   pub fn insert(&mut self, key: K, value: V, until: u64) {
      const LIMIT: usize = 512;
      if self.values.len() >= LIMIT && !self.values.contains_key(&key) {
         self.values.clear();
      }
      self.values.insert(key, (until, value));
   }

   pub fn clear(&mut self) {
      self.values.clear();
   }
}

/// Ids in a comma or space separated list.
#[must_use]
pub fn ids(list: &str) -> HashSet<u64> {
   list
      .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
      .filter_map(|item| item.trim().parse().ok())
      .collect()
}

/// `content` with the people in `names` by name and custom emoji as `:name:`.
#[must_use]
pub fn plain(content: &str, names: &[(u64, String)]) -> String {
   let mut out = String::with_capacity(content.len());
   for span in content.split_inclusive('>') {
      let written = span.strip_suffix('>').and_then(|closed| {
         let at = closed.rfind('<')?;
         Some((at, readable(&closed[at + 1..], names)?))
      });
      if let Some((at, text)) = written {
         out.push_str(&span[..at]);
         out.push_str(&text);
      } else {
         out.push_str(span);
      }
   }
   out
}

/// The inside of one `<...>` as the chat shows it.
fn readable(inside: &str, names: &[(u64, String)]) -> Option<String> {
   if let Some(user) = inside.strip_prefix('@') {
      let user = user.strip_prefix('!').unwrap_or(user).parse::<u64>().ok()?;
      return names
         .iter()
         .find(|(id, _)| *id == user)
         .map(|(_, name)| format!("@{name}"));
   }
   let emoji = inside
      .strip_prefix("a:")
      .or_else(|| inside.strip_prefix(':'))?;
   let (name, id) = emoji.split_once(':')?;
   id.parse::<u64>().ok()?;
   Some(format!(":{name}:"))
}

/// The banner text: the message cut to `limit` characters, or a word about
/// its files when it has no text.
#[must_use]
pub fn preview(content: &str, files: usize, limit: usize) -> String {
   let text = content.trim();
   if text.is_empty() {
      return match files {
         0 => "Sent a message".to_owned(),
         1 => "Sent a file".to_owned(),
         n => format!("Sent {n} files"),
      };
   }
   cut(text, limit)
}

/// `text` cut to `limit` characters, with "..." when something is gone.
#[must_use]
pub fn cut(text: &str, limit: usize) -> String {
   let mut chars = text.chars();
   let kept: String = chars.by_ref().take(limit.max(1)).collect();
   if chars.next().is_some() {
      format!("{}...", kept.trim_end())
   } else {
      kept
   }
}

/// Where someone's picture is, or Discord's own for a person without one.
#[must_use]
pub fn avatar(user: u64, hash: Option<&str>) -> String {
   match hash.filter(|hash| !hash.is_empty()) {
      Some(hash) => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=64"),
      None => {
         format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (user >> 22) % 6
         )
      },
   }
}

/// Field `number` of a protobuf message, when it holds bytes.
fn field(mut bytes: &[u8], number: u64) -> Option<&[u8]> {
   while !bytes.is_empty() {
      let key = varint(&mut bytes)?;
      let skip = match key & 7 {
         0 => {
            varint(&mut bytes)?;
            continue;
         },
         1 => 8,
         2 => usize::try_from(varint(&mut bytes)?).ok()?,
         5 => 4,
         _ => return None,
      };
      let value = bytes.get(..skip)?;
      if key == number << 3 | 2 {
         return Some(value);
      }
      bytes = &bytes[skip..];
   }
   None
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
   let mut value = 0_u64;
   for shift in (0..64).step_by(7) {
      let (&byte, rest) = bytes.split_first()?;
      *bytes = rest;
      value |= u64::from(byte & 0x7F) << shift;
      if byte & 0x80 == 0 {
         return Some(value);
      }
   }
   None
}

/// Whether Discord's saved account settings have you on Do Not Disturb: the
/// wrapped text in field 1 of the status settings, field 11.
#[must_use]
pub fn saved_dnd(settings: &[u8]) -> bool {
   field(settings, 11)
      .and_then(|status| field(status, 1))
      .and_then(|status| field(status, 1))
      == Some(b"dnd")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn rules() -> Rules {
      Rules {
         dms:            true,
         groups:         false,
         ignore_bots:    false,
         friends:        true,
         respect_dnd:    false,
         most:           3,
         ignored_users:  ids("5, 6"),
         always_channel: ids("77"),
      }
   }

   fn seen(author: u64, place: Place) -> Seen {
      Seen {
         me: 1,
         author,
         channel: 10,
         place: Some(place),
         bot: false,
         open: false,
      }
   }

   #[test]
   fn places() {
      assert_eq!(Place::of(Some(1), None), Some(Place::Dm));
      assert_eq!(Place::of(Some(3), None), Some(Place::Group));
      assert_eq!(Place::of(Some(0), Some(9)), Some(Place::Server));
      assert_eq!(Place::of(None, Some(9)), Some(Place::Server));
      assert_eq!(Place::of(None, None), None);
      assert_eq!(Place::of(Some(0), None), None);
   }

   #[test]
   fn verdicts() {
      let rules = rules();
      assert_eq!(verdict(&seen(2, Place::Dm), &rules), Verdict::UnlessMuted);
      assert_eq!(verdict(&seen(1, Place::Dm), &rules), Verdict::Skip);
      assert_eq!(verdict(&seen(5, Place::Dm), &rules), Verdict::Skip);
      assert_eq!(verdict(&seen(2, Place::Group), &rules), Verdict::Skip);
      assert_eq!(verdict(&seen(2, Place::Server), &rules), Verdict::AsServer);
      let always = Seen {
         channel: 77,
         ..seen(2, Place::Server)
      };
      assert_eq!(verdict(&always, &rules), Verdict::Show);
      let open = Seen {
         open: true,
         ..always
      };
      assert_eq!(verdict(&open, &rules), Verdict::Skip);
      let bot = Seen {
         bot: true,
         ..seen(2, Place::Dm)
      };
      assert_eq!(verdict(&bot, &rules), Verdict::UnlessMuted);
      let no_bots = Rules {
         ignore_bots: true,
         ..rules
      };
      assert_eq!(verdict(&bot, &no_bots), Verdict::Skip);
      assert_eq!(
         verdict(
            &Seen {
               bot: true,
               ..always
            },
            &no_bots
         ),
         Verdict::Skip
      );
   }

   #[test]
   fn missing_private_type_resolves_before_dm_and_group_switches() {
      let unknown = Seen {
         place: None,
         ..seen(2, Place::Dm)
      };
      let rules = rules();
      assert_eq!(verdict(&unknown, &rules), Verdict::ResolvePrivate);
      assert_eq!(
         verdict(
            &Seen {
               place: Place::of(Some(3), None),
               ..unknown
            },
            &rules
         ),
         Verdict::Skip
      );
      let only_groups = Rules {
         dms: false,
         groups: true,
         ..rules
      };
      assert_eq!(verdict(&unknown, &only_groups), Verdict::ResolvePrivate);
      assert_eq!(
         verdict(
            &Seen {
               place: Place::of(Some(3), None),
               ..unknown
            },
            &only_groups
         ),
         Verdict::UnlessMuted
      );
      assert_eq!(verdict(&seen(2, Place::Dm), &only_groups), Verdict::Skip);
      assert_eq!(
         verdict(&unknown, &Rules {
            groups: false,
            ..only_groups
         }),
         Verdict::Skip
      );
   }

   #[test]
   fn levels() {
      assert_eq!(Level::of(None, None), Level::Nothing);
      assert_eq!(Level::of(Some(0), None), Level::All);
      assert_eq!(Level::of(Some(3), None), Level::Nothing);
      assert_eq!(Level::of(None, Some(99)), Level::Nothing);
      assert_eq!(Level::of(None, Some(0)), Level::All);
      assert_eq!(Level::of(None, Some(3)), Level::Mentions);
      assert_eq!(Level::of(Some(2), Some(0)), Level::Nothing);
      assert_eq!(Level::of(Some(3), Some(0)), Level::All);
      assert_eq!(Level::of(Some(0), Some(2)), Level::All);
   }

   #[test]
   fn servers() {
      assert!(server_wants(false, Level::All, false));
      assert!(!server_wants(true, Level::All, false));
      assert!(!server_wants(false, Level::Mentions, false));
      assert!(server_wants(false, Level::Mentions, true));
      assert!(!server_wants(true, Level::Mentions, true));
      assert!(!server_wants(false, Level::Nothing, true));
      assert!(!mentions_user("hi <@12> <@&1> @everyone", 1));
      assert!(mentions_user("hi <@1>", 1));
      assert!(mentions_user("hi <@!1>", 1));
   }

   #[test]
   fn repeated_dispatches_are_ignored_without_spending_the_burst_limit() {
      let mut delivery = Delivery::default();
      let message = Notice::Message(7);
      let request = Notice::Relationship(7, 3);
      let accepted = Notice::Relationship(7, 1);
      assert!(delivery.first(message, 100));
      assert!(!delivery.first(message, 101));
      assert!(delivery.first(request, 101));
      assert!(!delivery.first(request, 102));
      assert!(delivery.first(accepted, 102));
      delivery.relationship_removed(7);
      assert!(delivery.first(request, 103));
      assert!(!delivery.first(message, 103));
      assert!(delivery.first(message, 100 + REPLAY_MS));
   }

   #[test]
   fn replay_history_is_bounded_and_duplicate_check_precedes_eviction() {
      let mut delivery = Delivery::default();
      for id in 0..REPLAY_LIMIT as u64 {
         assert!(delivery.first(Notice::Message(id), 1));
      }
      assert!(!delivery.first(Notice::Message(0), 1));
      assert!(delivery.first(Notice::Message(REPLAY_LIMIT as u64), 1));
      assert_eq!(delivery.order.len(), REPLAY_LIMIT);
      assert_eq!(delivery.recent.len(), REPLAY_LIMIT);
      assert!(delivery.first(Notice::Message(0), 1));
   }

   #[test]
   fn a_burst_does_not_queue_and_recovers_a_slot_after_one_second() {
      let mut delivery = Delivery::default();
      assert!(delivery.room(100, 2));
      assert!(delivery.allow(100, 2));
      assert!(delivery.allow(500, 2));
      assert!(!delivery.room(999, 2));
      assert!(!delivery.allow(1_099, 2));
      assert!(delivery.room(1_100, 2));
      assert!(!delivery.room(1_100, 1));
      assert!(delivery.allow(1_100, 2));
      assert!(!delivery.allow(1_101, 2));
   }

   #[test]
   fn cached_settings_expire_and_can_be_invalidated() {
      let mut cache = Cache::default();
      cache.insert((7, 10), Level::Mentions, 500);
      assert_eq!(cache.get(&(7, 10), 499), Some(&Level::Mentions));
      assert_eq!(cache.get(&(7, 10), 500), None);
      cache.insert((7, 10), Level::All, 900);
      cache.clear();
      assert_eq!(cache.get(&(7, 10), 501), None);
   }

   #[test]
   fn previews() {
      assert_eq!(preview("hello", 0, 10), "hello");
      assert_eq!(preview("hello world", 0, 5), "hello...");
      assert_eq!(preview("  ", 2, 5), "Sent 2 files");
      assert_eq!(preview("", 0, 5), "Sent a message");
   }

   #[test]
   fn marks_read_as_names() {
      let names = [(5, "amy".to_owned())];
      assert_eq!(plain("hi <@5> <@!5> <@6>", &names), "hi @amy @amy <@6>");
      assert_eq!(
         plain("<a:wave:12><:ok:3> a < b > c", &names),
         ":wave::ok: a < b > c"
      );
      assert_eq!(plain("5 < 6", &names), "5 < 6");
      assert_eq!(
         plain("<<<@5> <> unfinished <", &names),
         "<<@amy <> unfinished <"
      );
      let long = "<".repeat(8_000);
      assert_eq!(plain(&long, &names), long);
   }

   #[test]
   fn avatars() {
      assert!(avatar(9, Some("abc")).ends_with("/avatars/9/abc.png?size=64"));
      assert!(avatar(6 << 22, None).ends_with("/embed/avatars/0.png"));
   }

   #[test]
   fn status_from_saved_settings() {
      // Field 1 as a number, field 2 as bytes, then field 11 { 1 { 1 "dnd" } }.
      let saved = [
         8, 0x96, 1, 18, 2, 9, 9, 90, 7, 10, 5, 10, 3, b'd', b'n', b'd',
      ];
      assert!(saved_dnd(&saved));
      let online = [90, 10, 10, 8, 10, 6, b'o', b'n', b'l', b'i', b'n', b'e'];
      assert!(!saved_dnd(&online));
      assert!(!saved_dnd(&saved[..12]));
      assert!(!saved_dnd(&[]));
   }
}
