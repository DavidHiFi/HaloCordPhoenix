//! The original's fixed lists: ban reasons, how much history a ban deletes, and timeout lengths.

pub const BAN_REASONS: [&str; 4] = [
   "Suspicious account or spam",
   "Compromised or hacked account",
   "Non-respect of server rules",
   "Other",
];

pub const DELETE_OPTIONS: [&str; 4] = [
   "Don't delete anything",
   "Last hour",
   "Last 24 hours",
   "Last 7 days",
];

/// The original selects "Last hour" at first.
pub const DELETE_DEFAULT: usize = 1;

pub const TIMEOUTS: [&str; 6] = ["60 sec", "5 min", "10 min", "1 hour", "1 day", "1 week"];

/// Where "Other" is in the ban reasons. Picking it shows the box to write one.
pub const OTHER: usize = 3;

/// One role of the open server.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Role {
   pub id: u64,
   pub name: String,
   pub color: u32,
}

/// A voice or stage channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Voice {
   pub id: u64,
   pub name: String,
   pub position: i64,
}

/// What a person is called in the original's boxes and toasts.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Names {
   pub username: Option<String>,
   pub global: Option<String>,
   pub nick: Option<String>,
}

impl Names {
   /// The name in a box's title.
   #[must_use]
   pub fn shown(&self) -> &str {
      self
         .global
         .as_deref()
         .or(self.username.as_deref())
         .unwrap_or("this user")
   }

   /// The `@name` the toasts use.
   #[must_use]
   pub fn tag(&self) -> String {
      self
         .username
         .as_ref()
         .map_or_else(|| "This user".to_owned(), |name| format!("@{name}"))
   }

   /// What the nickname box starts with.
   #[must_use]
   pub fn start(&self) -> &str {
      self
         .nick
         .as_deref()
         .or(self.username.as_deref())
         .unwrap_or_default()
   }
}

/// The role's colour, or Discord's grey for a role without one.
#[must_use]
pub fn role_hex(color: u32) -> String {
   if color == 0 {
      "#80848e".to_owned()
   } else {
      format!("#{:06x}", color & 0x00ff_ffff)
   }
}

/// The dot beside a role: filled when the person has it, a ring when not.
#[must_use]
pub fn role_svg(color: u32, has: bool) -> String {
   let hex = role_hex(color);
   let shape = if has {
      "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z"
   } else {
      "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zm0 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11z"
   };
   format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"{hex}\" \
       fill-rule=\"evenodd\" d=\"{shape}\"/></svg>"
   )
}

/// Drops the same channel listed twice and puts the rest in Discord's order.
#[must_use]
pub fn in_order(mut channels: Vec<Voice>) -> Vec<Voice> {
   channels.sort_by_key(|channel| (channel.position, channel.id));
   channels.dedup_by_key(|channel| channel.id);
   channels
}

/// The roles whose name holds `search`, by their place in the list.
#[must_use]
pub fn matching(roles: &[Role], search: &str) -> Vec<usize> {
   let search = search.to_lowercase();
   roles
      .iter()
      .enumerate()
      .filter(|(_, role)| role.name.to_lowercase().contains(&search))
      .map(|(at, _)| at)
      .collect()
}

/// The toast after Change Nickname: the new name, or "(reset)" when it was cleared.
#[must_use]
pub fn renamed(nick: &str) -> String {
   let nick = nick.trim();
   format!(
      "Nickname changed → {}",
      if nick.is_empty() { "(reset)" } else { nick }
   )
}

/// Keeps at most the 32 letters the original's nickname box allows.
#[must_use]
pub fn clip_nick(nick: &str) -> String {
   nick.trim().chars().take(32).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn renamed_says_reset_when_empty() {
      assert_eq!(renamed("  "), "Nickname changed → (reset)");
      assert_eq!(renamed(" Bob "), "Nickname changed → Bob");
   }

   #[test]
   fn nick_is_clipped_to_32() {
      assert_eq!(clip_nick(&"x".repeat(40)).chars().count(), 32);
      assert_eq!(clip_nick(" ab "), "ab");
   }

   #[test]
   fn names_fall_back() {
      let mut names = Names::default();
      assert_eq!(
         (names.shown(), names.tag().as_str(), names.start()),
         ("this user", "This user", "")
      );
      names.username = Some("bob".to_owned());
      assert_eq!(
         (names.shown(), names.tag().as_str(), names.start()),
         ("bob", "@bob", "bob")
      );
      names.global = Some("Bob".to_owned());
      names.nick = Some("Bobby".to_owned());
      assert_eq!((names.shown(), names.start()), ("Bob", "Bobby"));
   }

   #[test]
   fn roles_are_drawn_and_found() {
      assert_eq!(role_hex(0), "#80848e");
      assert_eq!(role_hex(0x00ff), "#0000ff");
      assert_ne!(role_svg(1, true), role_svg(1, false));
      let role = |id, name: &str| Role {
         id,
         name: name.to_owned(),
         color: 0,
      };
      let roles = [role(1, "Admin"), role(2, "Mod"), role(3, "administrator")];
      assert_eq!(matching(&roles, "ADMIN"), [0, 2]);
      assert_eq!(matching(&roles, ""), [0, 1, 2]);
   }

   #[test]
   fn channels_are_sorted_once() {
      let voice = |id, position| Voice {
         id,
         name: "a".to_owned(),
         position,
      };
      let list = in_order(vec![voice(3, 2), voice(1, 1), voice(3, 2)]);
      assert_eq!(
         list.iter().map(|channel| channel.id).collect::<Vec<_>>(),
         [1, 3]
      );
   }

   #[test]
   fn lists_match_the_original() {
      assert_eq!(BAN_REASONS[3], "Other");
      assert_eq!(DELETE_OPTIONS[DELETE_DEFAULT], "Last hour");
      assert_eq!(TIMEOUTS[5], "1 week");
   }
}
