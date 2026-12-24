//! What the server profile panel shows, with no Discord calls.

/// The account as the client's cache keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
   pub id:          u64,
   pub username:    Option<String>,
   pub global_name: Option<String>,
   pub avatar:      Option<String>,
}

/// The account's member entry in one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
   pub nick:   Option<String>,
   pub avatar: Option<String>,
}

/// What the panel draws: one line, so it never clips at a larger text size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
   pub title: String,
   pub image: Option<String>,
}

fn filled(text: Option<&str>) -> Option<&str> {
   text.map(str::trim).filter(|text| !text.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileAction {
   Account,
   Server,
   Switch,
}

impl ProfileAction {
   pub fn label(self, server_first: bool) -> &'static str {
      match self {
         Self::Account => "View Account Profile",
         Self::Server => "View Server Profile",
         Self::Switch if server_first => "Show Account Profile First",
         Self::Switch => "Show Server Profile First",
      }
   }
}

pub fn profile_actions(in_server: bool, server_first: bool) -> Vec<ProfileAction> {
   use ProfileAction::{Account, Server, Switch};
   match (in_server, server_first) {
      (false, _) => vec![Account],
      (true, false) => vec![Account, Server, Switch],
      (true, true) => vec![Server, Account, Switch],
   }
}

pub fn account_profile_link(user: u64) -> String {
   format!("discord://-/users/{user}")
}

pub fn profile_route(guild: u64, user: u64) -> String {
   format!("/users/{user}/profile?guild_id={guild}")
}

pub fn profile_text(nick: Option<&str>, pronouns: Option<&str>, bio: Option<&str>) -> String {
   let fields = [("Nickname", nick), ("Pronouns", pronouns), ("About me", bio)]
      .into_iter()
      .filter_map(|(label, value)| filled(value).map(|value| format!("{label}\n{value}")))
      .collect::<Vec<_>>();
   if fields.is_empty() {
      "You haven't added any profile text for this server.".to_owned()
   } else {
      fields.join("\n\n")
   }
}

/// The panel for `account` in the server `guild`, or none where the account has no server profile
/// there (neither a nickname nor a server picture), as HaloCord showed it only where one existed.
#[must_use]
pub fn shown(account: &Account, member: &Member, guild: u64, picture: bool) -> Option<Shown> {
   let nick = filled(member.nick.as_deref());
   let server_avatar = filled(member.avatar.as_deref());
   if nick.is_none() && server_avatar.is_none() {
      return None;
   }
   let name = nick
      .or_else(|| filled(account.global_name.as_deref()))
      .or_else(|| filled(account.username.as_deref()))
      .unwrap_or("You");
   let image = picture.then(|| match server_avatar {
      Some(hash) => guild_avatar_url(guild, account.id, hash),
      None => account_avatar_url(account.id, filled(account.avatar.as_deref())),
   });
   Some(Shown {
      title: cut(name, 40),
      image,
   })
}

fn extension(hash: &str) -> &'static str {
   if hash.starts_with("a_") { "gif" } else { "png" }
}

/// The address of a server picture.
#[must_use]
pub fn guild_avatar_url(guild: u64, user: u64, hash: &str) -> String {
   format!(
      "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.{}?size=64",
      extension(hash)
   )
}

/// The address of the account's own picture, or Discord's default one.
#[must_use]
pub fn account_avatar_url(user: u64, hash: Option<&str>) -> String {
   match hash {
      Some(hash) => {
         format!("https://cdn.discordapp.com/avatars/{user}/{hash}.{}?size=64", extension(hash))
      },
      None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

/// `text` cut to `max` characters, with an ellipsis when cut.
#[must_use]
pub fn cut(text: &str, max: usize) -> String {
   if text.chars().count() <= max {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
   out.push('\u{2026}');
   out
}

/// The keys the client's cache may file the account's member entry under, server first.
#[must_use]
pub fn member_keys(guild: u64, user: u64) -> [String; 2] {
   [format!("{guild:020}:{user:020}"), format!("{user:020}:{guild:020}")]
}

/// The key the client's cache files a server or a user under.
#[must_use]
pub fn cache_key(id: u64) -> String {
   format!("{id:020}")
}

/// The `LIKE` pattern for `channel`'s cache row, whichever server holds it (`<guild:020>:<channel:020>`).
#[must_use]
pub fn channel_pattern(channel: u64) -> String {
   format!("%:{channel:020}")
}

/// The server in a channel row's cache key, `None` for a DM's (server 0). Sunbird's desktop place
/// never names the server, so it is read from here.
#[must_use]
pub fn guild_in_key(key: &str) -> Option<u64> {
   key.split_once(':')?.0.parse().ok().filter(|guild| *guild != 0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn profile_actions_follow_the_open_place_and_saved_order() {
      use ProfileAction::{Account, Server, Switch};
      assert_eq!(profile_actions(false, false), vec![Account]);
      assert_eq!(profile_actions(false, true), vec![Account]);
      assert_eq!(profile_actions(true, false), vec![Account, Server, Switch]);
      assert_eq!(profile_actions(true, true), vec![Server, Account, Switch]);
      assert_eq!(Switch.label(false), "Show Server Profile First");
      assert_eq!(Switch.label(true), "Show Account Profile First");
      assert_eq!(account_profile_link(123), "discord://-/users/123");
   }

   #[test]
   fn profile_request_names_the_account_and_server() {
      assert_eq!(profile_route(42, 123), "/users/123/profile?guild_id=42");
   }

   #[test]
   fn profile_text_omits_blank_fields_and_keeps_bio_line_breaks() {
      assert_eq!(
         profile_text(Some("  Halo  "), Some(" "), Some("First line\nSecond line")),
         "Nickname\nHalo\n\nAbout me\nFirst line\nSecond line"
      );
      assert_eq!(profile_text(None, Some("they/them"), None), "Pronouns\nthey/them");
      assert_eq!(
         profile_text(None, None, Some(" ")),
         "You haven't added any profile text for this server."
      );
   }

   #[test]
   fn the_server_comes_from_the_channel_key() {
      assert_eq!(channel_pattern(42), "%:00000000000000000042");
      assert_eq!(guild_in_key("00112233445566778899:00000000000000000042"), Some(112_233_445_566_778_899));
      assert_eq!(guild_in_key("00000000000000000000:00000000000000000042"), None);
      assert_eq!(guild_in_key("junk"), None);
   }

   const GUILD: u64 = 1_111_111_111_111_111_111;

   fn account() -> Account {
      Account {
         id:          222_222_222_222_222_222,
         username:    Some("halo".to_owned()),
         global_name: Some("Halo".to_owned()),
         avatar:      Some("abc".to_owned()),
      }
   }

   #[test]
   fn a_nickname_and_server_picture_show() {
      let member = Member {
         nick:   Some("Server Halo".to_owned()),
         avatar: Some("a_def".to_owned()),
      };
      let shown = shown(&account(), &member, GUILD, true).expect("shown");
      assert_eq!(shown.title, "Server Halo");
      assert_eq!(
         shown.image.as_deref(),
         Some(
            "https://cdn.discordapp.com/guilds/1111111111111111111/users/222222222222222222/\
             avatars/a_def.gif?size=64"
         )
      );
   }

   #[test]
   fn without_a_server_profile_nothing_shows() {
      assert_eq!(shown(&account(), &Member::default(), GUILD, true), None);
      let blank = Member {
         nick:   Some("  ".to_owned()),
         avatar: None,
      };
      assert_eq!(shown(&account(), &blank, GUILD, true), None);
   }

   #[test]
   fn a_server_picture_alone_shows_the_account_name() {
      let member = Member {
         nick:   None,
         avatar: Some("def".to_owned()),
      };
      let mut account = account();
      assert_eq!(shown(&account, &member, GUILD, false).expect("shown").title, "Halo");
      account.global_name = None;
      assert_eq!(shown(&account, &member, GUILD, false).expect("shown").title, "halo");
      account.username = None;
      let shown_now = shown(&account, &member, GUILD, false).expect("shown");
      assert_eq!(shown_now.title, "You");
      assert_eq!(shown_now.image, None);
   }

   #[test]
   fn a_nickname_alone_shows_the_account_picture() {
      let member = Member {
         nick:   Some("N".to_owned()),
         avatar: None,
      };
      assert_eq!(
         shown(&account(), &member, GUILD, true).expect("shown").image.as_deref(),
         Some("https://cdn.discordapp.com/avatars/222222222222222222/abc.png?size=64")
      );
   }

   #[test]
   fn default_avatar_follows_the_id() {
      assert_eq!(
         account_avatar_url(222_222_222_222_222_222, None),
         format!("https://cdn.discordapp.com/embed/avatars/{}.png", (222_222_222_222_222_222u64 >> 22) % 6)
      );
   }

   #[test]
   fn long_text_is_cut() {
      assert_eq!(cut("abcdef", 4), "abc\u{2026}");
      assert_eq!(cut("abc", 4), "abc");
      assert_eq!(cut("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 3), "\u{e9}\u{e9}\u{2026}");
   }

   #[test]
   fn cache_keys_are_padded() {
      assert_eq!(cache_key(42), "00000000000000000042");
      assert_eq!(member_keys(1, 2), [
         "00000000000000000001:00000000000000000002".to_owned(),
         "00000000000000000002:00000000000000000001".to_owned()
      ]);
   }
}
