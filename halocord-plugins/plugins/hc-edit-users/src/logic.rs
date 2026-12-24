//! The saved edits, one person per line:
//! `user id = name | pronouns | #banner colour | tag | switches`, where the switches are a comma
//! list of `no-nicks`, `prefer-nicks`, `default-avatar`, `no-server-avatar` and `no-server-banner`.

use std::collections::BTreeMap;

/// The longest name or pronouns kept.
pub const LONGEST: usize = 100;

/// Which tag shows beside a person's name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tag {
   /// Whatever Discord says.
   #[default]
   Default,
   /// The App tag.
   App,
   /// The Official tag.
   Official,
   /// The Server tag.
   Server,
   /// No tag at all.
   Hide,
}

impl Tag {
   pub const ALL: [(Self, &'static str, &'static str); 5] = [
      (Self::Default, "", "Default"),
      (Self::App, "app", "App"),
      (Self::Official, "official", "Official"),
      (Self::Server, "server", "Server"),
      (Self::Hide, "none", "Hide tag"),
   ];

   /// The word saved for this tag.
   #[must_use]
   pub fn word(self) -> &'static str {
      Self::ALL.iter().find(|(tag, ..)| *tag == self).map_or("", |(_, word, _)| word)
   }

   /// The tag a saved word names, `Default` for anything else.
   #[must_use]
   pub fn from_word(word: &str) -> Self {
      let word = word.trim().to_ascii_lowercase();
      Self::ALL.iter().find(|(_, known, _)| !known.is_empty() && *known == word).map_or(Self::Default, |(tag, ..)| *tag)
   }

   /// The `bot` and `system` flags a user object gets, from the ones it has.
   #[must_use]
   pub const fn flags(self, bot: bool, system: bool) -> (bool, bool) {
      match self {
         Self::Default => (bot, system),
         Self::App => (true, system),
         Self::Official => (true, true),
         Self::Server => (bot, true),
         Self::Hide => (false, false),
      }
   }
}

/// The on/off edits, in the order the editor shows them.
pub const SWITCHES: [(&str, &str); 5] = [
   ("no-nicks", "Hide server nicknames"),
   ("prefer-nicks", "Prefer server nicknames over my name"),
   ("default-avatar", "Use Discord's default avatar"),
   ("no-server-avatar", "Hide server avatars"),
   ("no-server-banner", "Hide server banners"),
];

/// One person's edits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
   pub name:     String,
   pub pronouns: String,
   /// The banner colour as `0xRRGGBB`.
   pub banner:   Option<u32>,
   pub tag:      Tag,
   /// Which of [`SWITCHES`] are on.
   pub switches: [bool; 5],
}

/// What happens to a server nickname.
#[derive(Debug, PartialEq, Eq)]
pub enum Nick {
   Keep,
   Set(String),
   Clear,
}

impl Edit {
   #[must_use]
   pub fn is_empty(&self) -> bool {
      *self == Self::default()
   }

   #[must_use]
   pub const fn on(&self, switch: usize) -> bool {
      switch < self.switches.len() && self.switches[switch]
   }

   /// What a member's server nickname `nick` becomes.
   #[must_use]
   pub fn nick(&self, nick: Option<&str>) -> Nick {
      let nick = nick.filter(|nick| !nick.is_empty());
      if self.on(0) {
         return match (self.name.is_empty(), nick) {
            (false, Some(nick)) if nick == self.name => Nick::Keep,
            (false, _) => Nick::Set(self.name.clone()),
            (true, Some(_)) => Nick::Clear,
            (true, None) => Nick::Keep,
         };
      }
      if self.name.is_empty() || nick == Some(self.name.as_str()) || self.on(1) && nick.is_some() {
         return Nick::Keep;
      }
      Nick::Set(self.name.clone())
   }
}

/// One line, trimmed, no `|`, at most [`LONGEST`] characters.
#[must_use]
pub fn clean(text: &str) -> String {
   let flat: String = text.chars().map(|letter| if letter.is_control() || letter == '|' { ' ' } else { letter }).collect();
   flat.trim().chars().take(LONGEST).collect::<String>().trim_end().to_owned()
}

/// `#RGB`, `RRGGBB` and the like as `0xRRGGBB`.
#[must_use]
pub fn colour(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let full: String = match hex.len() {
      3 => hex.chars().flat_map(|digit| [digit, digit]).collect(),
      6 => hex.to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&full, 16).ok()
}

/// The edits in `text`. Lines that are not `id = …` are skipped, and a later line wins.
#[must_use]
pub fn parse(text: &str) -> BTreeMap<u64, Edit> {
   let mut edits = BTreeMap::new();
   for line in text.lines() {
      let Some((id, rest)) = line.split_once('=') else {
         continue;
      };
      let Ok(id) = id.trim().parse::<u64>() else {
         continue;
      };
      let mut fields = rest.split('|').map(str::trim);
      let mut edit = Edit {
         name: clean(fields.next().unwrap_or_default()),
         pronouns: clean(fields.next().unwrap_or_default()),
         banner: colour(fields.next().unwrap_or_default()),
         tag: Tag::from_word(fields.next().unwrap_or_default()),
         switches: [false; 5],
      };
      for word in fields.next().unwrap_or_default().split(',').map(str::trim) {
         if let Some(index) = SWITCHES.iter().position(|(known, _)| *known == word) {
            edit.switches[index] = true;
         }
      }
      if !edit.is_empty() {
         edits.insert(id, edit);
      }
   }
   edits
}

/// The text [`parse`] reads back.
#[must_use]
pub fn render(edits: &BTreeMap<u64, Edit>) -> String {
   edits
      .iter()
      .filter(|(_, edit)| !edit.is_empty())
      .map(|(id, edit)| {
         let banner = edit.banner.map(|colour| format!("#{colour:06X}")).unwrap_or_default();
         let switches: Vec<&str> =
            SWITCHES.iter().zip(edit.switches).filter(|(_, on)| *on).map(|((word, _), _)| *word).collect();
         format!("{id} = {} | {} | {banner} | {} | {}", edit.name, edit.pronouns, edit.tag.word(), switches.join(","))
            .trim_end_matches([' ', '|'])
            .to_owned()
      })
      .collect::<Vec<_>>()
      .join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn round_trip() {
      let text = "123456789012345678 = Bestie | she/her | #f80 | app | no-server-avatar,no-nicks";
      let edits = parse(text);
      let edit = &edits[&123_456_789_012_345_678];
      assert_eq!(edit.name, "Bestie");
      assert_eq!(edit.banner, Some(0xFF_88_00));
      assert_eq!(edit.tag, Tag::App);
      assert!(edit.on(0) && edit.on(3) && !edit.on(1));
      assert_eq!(render(&edits), "123456789012345678 = Bestie | she/her | #FF8800 | app | no-nicks,no-server-avatar");
      assert_eq!(parse(&render(&edits)), edits);
   }

   #[test]
   fn short_lines_and_junk() {
      let edits = parse("12 = Only a name\nnot a line\n13 =   |  | nope\n");
      assert_eq!(edits.len(), 1);
      assert_eq!(render(&edits), "12 = Only a name");
   }

   #[test]
   fn nicknames() {
      let named = Edit { name: "Bee".to_owned(), ..Edit::default() };
      assert_eq!(named.nick(Some("Server Bee")), Nick::Set("Bee".to_owned()));
      assert_eq!(named.nick(Some("Bee")), Nick::Keep);
      let prefer = Edit { switches: [false, true, false, false, false], ..named.clone() };
      assert_eq!(prefer.nick(Some("Server Bee")), Nick::Keep);
      assert_eq!(prefer.nick(None), Nick::Set("Bee".to_owned()));
      let hide = Edit { switches: [true, false, false, false, false], ..Edit::default() };
      assert_eq!(hide.nick(Some("Server Bee")), Nick::Clear);
      assert_eq!(hide.nick(None), Nick::Keep);
   }

   #[test]
   fn tags() {
      assert_eq!(Tag::from_word("OFFICIAL"), Tag::Official);
      assert_eq!(Tag::from_word(""), Tag::Default);
      assert_eq!(Tag::Hide.flags(true, true), (false, false));
      assert_eq!(Tag::Server.flags(true, false), (true, true));
   }
}
