//! Who may reach you through Do Not Disturb, and what the banner says.

use std::collections::BTreeSet;

/// Discord's flag on a message sent with `@silent`.
pub const SILENT: u64 = 1 << 12;

/// The channels a message mentions as `<#id>`, in order, each once.
pub fn channel_mentions(text: &str) -> Vec<u64> {
   let mut out: Vec<u64> = Vec::new();
   for part in text.split("<#").skip(1) {
      if let Some(id) = part.split_once('>').and_then(|(id, _)| id.parse().ok())
         && !out.contains(&id)
      {
         out.push(id);
      }
   }
   out
}

/// Ids typed into a setting, tidied the way the original keeps them: `1, 2, 3`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn tidy(text: &str) -> String {
   ids(text).iter().map(u64::to_string).collect::<Vec<_>>().join(", ")
}

/// The ids in a comma separated list, skipping anything that is not one.
pub fn ids(text: &str) -> BTreeSet<u64> {
   text.split(',').filter_map(|part| part.split_whitespace().collect::<String>().parse().ok()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
   Online,
   Idle,
   Dnd,
   Invisible,
}

impl Status {
   pub fn parse(text: &str) -> Option<Self> {
      match text {
         "online" => Some(Self::Online),
         "idle" => Some(Self::Idle),
         "dnd" => Some(Self::Dnd),
         "invisible" | "offline" => Some(Self::Invisible),
         _ => None,
      }
   }
}

/// The guilds, channels and people that may bypass your status.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Lists {
   pub guilds:   BTreeSet<u64>,
   pub channels: BTreeSet<u64>,
   pub users:    BTreeSet<u64>,
}

impl Lists {
   /// Both lists together, as the plugin checks them.
   pub fn with(&self, other: &Self) -> Self {
      Self {
         guilds:   self.guilds.union(&other.guilds).copied().collect(),
         channels: self.channels.union(&other.channels).copied().collect(),
         users:    self.users.union(&other.users).copied().collect(),
      }
   }
}

/// What the plugin knows about one new message.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Seen {
   pub author:      u64,
   pub channel:     u64,
   pub guild:       Option<u64>,
   /// A one to one DM, where a bypassing person always reaches you.
   pub dm:          bool,
   pub silent:      bool,
   pub empty:       bool,
   /// It pings you, everyone, or one of your roles.
   pub mentions_me: bool,
   /// The channel is open on screen.
   pub open:        bool,
}

/// How the settings shape the choice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
   pub status:         Status,
   pub respect_silent: bool,
   pub outside_dms:    bool,
   pub skip_open:      bool,
}

/// Whether `seen` gets a banner while you are `now`.
pub fn notifies(seen: &Seen, me: u64, now: Option<Status>, rules: Rules, lists: &Lists) -> bool {
   if seen.empty || seen.author == me || (rules.skip_open && seen.open) || now != Some(rules.status) {
      return false;
   }
   if rules.respect_silent && seen.silent {
      return false;
   }
   let place = seen.guild.is_some_and(|guild| lists.guilds.contains(&guild)) || lists.channels.contains(&seen.channel);
   if place && seen.mentions_me {
      return true;
   }
   lists.users.contains(&seen.author) && (seen.dm || (seen.mentions_me && rules.outside_dms))
}

/// The banner's title: the person, then the channel and its category in a server.
pub fn title(person: &str, channel: Option<&str>, category: Option<&str>) -> String {
   match (channel, category) {
      (Some(channel), Some(category)) => format!("{person} (#{channel}, {category})"),
      (Some(channel), None) => format!("{person} (#{channel})"),
      _ => person.to_owned(),
   }
}

/// The message with channel and person mentions written as names, `#general` and `@Name`.
pub fn readable(text: &str, channel: &dyn Fn(u64) -> Option<String>, person: &dyn Fn(u64) -> Option<String>) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(start) = rest.find('<') {
      out.push_str(&rest[..start]);
      let after = &rest[start..];
      let Some(end) = after.find('>') else {
         out.push_str(after);
         return out;
      };
      let inner = &after[1..end];
      let named = if let Some(id) = inner.strip_prefix('#') {
         id.parse().ok().and_then(channel).map(|name| format!("#{name}"))
      } else if let Some(id) = inner.strip_prefix("@!").or_else(|| inner.strip_prefix('@')) {
         id.parse().ok().and_then(person).map(|name| format!("@{name}"))
      } else {
         None
      };
      match named {
         Some(named) => out.push_str(&named),
         None => out.push_str(&after[..=end]),
      }
      rest = &after[end + 1..];
   }
   out.push_str(rest);
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const ME: u64 = 10;

   fn rules() -> Rules {
      Rules { status: Status::Dnd, respect_silent: true, outside_dms: false, skip_open: true }
   }

   fn seen() -> Seen {
      Seen { author: 20, channel: 30, guild: Some(40), mentions_me: true, ..Seen::default() }
   }

   #[test]
   fn tidies_ids() {
      assert_eq!(tidy(" 3,1 ,, 2 ,x"), "1, 2, 3");
      assert_eq!(ids("12 34, 5"), BTreeSet::from([1234, 5]));
      assert_eq!(Status::parse("dnd"), Some(Status::Dnd));
      assert_eq!(Status::parse("busy"), None);
   }

   #[test]
   fn lets_listed_places_through_on_a_ping() {
      let lists = Lists { guilds: BTreeSet::from([40]), ..Lists::default() };
      assert!(notifies(&seen(), ME, Some(Status::Dnd), rules(), &lists));
      assert!(!notifies(&Seen { mentions_me: false, ..seen() }, ME, Some(Status::Dnd), rules(), &lists));
      assert!(!notifies(&seen(), ME, Some(Status::Online), rules(), &lists));
      assert!(!notifies(&seen(), ME, None, rules(), &lists));
      assert!(!notifies(&Seen { silent: true, ..seen() }, ME, Some(Status::Dnd), rules(), &lists));
      let loud = Rules { respect_silent: false, ..rules() };
      assert!(notifies(&Seen { silent: true, ..seen() }, ME, Some(Status::Dnd), loud, &lists));
      assert!(!notifies(&Seen { open: true, ..seen() }, ME, Some(Status::Dnd), rules(), &lists));
      assert!(!notifies(&Seen { author: ME, ..seen() }, ME, Some(Status::Dnd), rules(), &lists));
      assert!(!notifies(&Seen { empty: true, ..seen() }, ME, Some(Status::Dnd), rules(), &lists));
      let channels = Lists { channels: BTreeSet::from([30]), ..Lists::default() };
      assert!(notifies(&seen(), ME, Some(Status::Dnd), rules(), &channels));
   }

   #[test]
   fn lets_listed_people_through_in_dms() {
      let lists = Lists { users: BTreeSet::from([20]), ..Lists::default() };
      let dm = Seen { guild: None, dm: true, mentions_me: false, ..seen() };
      assert!(notifies(&dm, ME, Some(Status::Dnd), rules(), &lists));
      assert!(!notifies(&seen(), ME, Some(Status::Dnd), rules(), &lists));
      let anywhere = Rules { outside_dms: true, ..rules() };
      assert!(notifies(&seen(), ME, Some(Status::Dnd), anywhere, &lists));
      let merged = Lists::default().with(&lists);
      assert_eq!(merged.users, BTreeSet::from([20]));
   }

   #[test]
   fn writes_the_banner() {
      assert_eq!(title("Sam", Some("general"), Some("Chat")), "Sam (#general, Chat)");
      assert_eq!(title("Sam", Some("general"), None), "Sam (#general)");
      assert_eq!(title("Sam", None, None), "Sam");
      let channel = |id| (id == 1).then(|| "general".to_owned());
      let person = |id| (id == 2).then(|| "Sam".to_owned());
      assert_eq!(channel_mentions("<#1> <#2><#1> <#x> <#3"), vec![1, 2]);
      assert_eq!(readable("hi <@2> see <#1> and <@!2> <#9> <a", &channel, &person), "hi @Sam see #general and @Sam <#9> <a");
   }
}
