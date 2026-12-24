//! Where each connected account leads, and the capped caches. No host calls, so it tests on the
//! host.

use std::collections::VecDeque;

/// One connected account, as a profile lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
   /// Discord's platform name, like `github` or `steam`.
   pub kind:     String,
   pub id:       String,
   pub name:     String,
   pub verified: bool,
}

/// What pressing a connection does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
   Open(String),
   Copy(String),
}

/// The name people know a platform by.
#[must_use]
pub fn platform_label(kind: &str) -> String {
   let known = match kind {
      "amazon-music" => "Amazon Music",
      "battlenet" => "Battle.net",
      "bluesky" => "Bluesky",
      "bungie" => "Bungie.net",
      "crunchyroll" => "Crunchyroll",
      "domain" => "Domain",
      "ebay" => "eBay",
      "epicgames" => "Epic Games",
      "facebook" => "Facebook",
      "github" => "GitHub",
      "instagram" => "Instagram",
      "leagueoflegends" => "League of Legends",
      "mastodon" => "Mastodon",
      "paypal" => "PayPal",
      "playstation" | "playstation-stg" => "PlayStation",
      "reddit" => "Reddit",
      "riotgames" => "Riot Games",
      "roblox" => "Roblox",
      "skype" => "Skype",
      "soundcloud" => "SoundCloud",
      "spotify" => "Spotify",
      "steam" => "Steam",
      "tiktok" => "TikTok",
      "twitch" => "Twitch",
      "twitter" | "twitter_legacy" => "X",
      "xbox" => "Xbox",
      "youtube" => "YouTube",
      _ => "",
   };
   if known.is_empty() {
      let mut chars = kind.chars();
      chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
   } else {
      known.to_owned()
   }
}

/// `text` safe inside a URL path segment.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The profile page Discord's own connection links open, or none for platforms with no public
/// page.
#[must_use]
pub fn user_url(connection: &Connection) -> Option<String> {
   let name = encode(&connection.name);
   let id = encode(&connection.id);
   Some(match connection.kind.as_str() {
      "bluesky" => format!("https://bsky.app/profile/{id}"),
      "domain" => format!("https://{}", connection.name),
      "ebay" => format!("https://www.ebay.com/usr/{name}"),
      "github" => format!("https://github.com/{name}"),
      "instagram" => format!("https://www.instagram.com/{name}"),
      "mastodon" => mastodon(&connection.name)?,
      "reddit" => format!("https://www.reddit.com/u/{name}"),
      "roblox" => format!("https://www.roblox.com/users/{id}/profile"),
      "soundcloud" => format!("https://soundcloud.com/{name}"),
      "spotify" => format!("https://open.spotify.com/user/{id}"),
      "steam" => format!("https://steamcommunity.com/profiles/{id}"),
      "tiktok" => format!("https://www.tiktok.com/@{name}"),
      "twitch" => format!("https://www.twitch.tv/{name}"),
      "twitter" | "twitter_legacy" => format!("https://x.com/{name}"),
      "youtube" => format!("https://www.youtube.com/channel/{id}"),
      _ => return None,
   })
}

/// `@user@server` (or `user@server`) as the account's page on its server.
fn mastodon(handle: &str) -> Option<String> {
   let (user, server) = handle.trim_start_matches('@').split_once('@')?;
   (!user.is_empty() && !server.is_empty() && !server.contains('/'))
      .then(|| format!("https://{server}/@{}", encode(user)))
}

/// What a press does: open the page, open Xbox's page for Xbox (which Discord gives no link), or
/// copy the name.
#[must_use]
pub fn target(connection: &Connection) -> Target {
   if let Some(url) = user_url(connection) {
      return Target::Open(url);
   }
   if connection.kind == "xbox" {
      return Target::Open(format!("https://www.xbox.com/en-US/play/user/{}", encode(&connection.name)));
   }
   Target::Copy(connection.name.clone())
}

/// A connection's button text: the name, the platform when asked, and a tick when verified.
#[must_use]
pub fn label(connection: &Connection, with_platform: bool) -> String {
   let mut text = if with_platform {
      format!("{}: {}", platform_label(&connection.kind), connection.name)
   } else {
      connection.name.clone()
   };
   if connection.verified {
      text.push_str(" ✓");
   }
   text
}

/// The Simple Icons logo for a platform, from the jsDelivr CDN.
#[must_use]
pub fn icon_url(kind: &str) -> Option<String> {
   let slug = match kind {
      "battlenet" => "battledotnet",
      "bluesky" => "bluesky",
      "crunchyroll" => "crunchyroll",
      "ebay" => "ebay",
      "epicgames" => "epicgames",
      "facebook" => "facebook",
      "github" => "github",
      "instagram" => "instagram",
      "leagueoflegends" => "leagueoflegends",
      "mastodon" => "mastodon",
      "paypal" => "paypal",
      "playstation" | "playstation-stg" => "playstation",
      "reddit" => "reddit",
      "riotgames" => "riotgames",
      "roblox" => "roblox",
      "soundcloud" => "soundcloud",
      "spotify" => "spotify",
      "steam" => "steam",
      "tiktok" => "tiktok",
      "twitch" => "twitch",
      "twitter" | "twitter_legacy" => "x",
      "xbox" => "xbox",
      "youtube" => "youtube",
      _ => return None,
   };
   Some(format!("https://cdn.jsdelivr.net/npm/simple-icons@13.21.0/icons/{slug}.svg"))
}

/// One line per connection, for the phone profile section.
#[must_use]
pub fn summary(connections: &[Connection]) -> String {
   connections
      .iter()
      .map(|connection| label(connection, true))
      .collect::<Vec<_>>()
      .join("\n")
}

/// The icon size setting as whole pixels, at least 1 and at most 256.
#[must_use]
pub fn icon_size(setting: f64) -> u32 {
   if setting.is_nan() {
      return 32;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let size = setting.round().clamp(1.0, 256.0) as u32;
   size
}

/// A map that keeps only its newest `cap` entries.
#[derive(Debug)]
pub struct Capped<K, V> {
   cap:     usize,
   entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V> Capped<K, V> {
   #[must_use]
   pub const fn new(cap: usize) -> Self {
      Self { cap, entries: VecDeque::new() }
   }

   /// The value under `key`, if kept.
   #[must_use]
   pub fn get(&self, key: &K) -> Option<&V> {
      self.entries.iter().find(|entry| &entry.0 == key).map(|entry| &entry.1)
   }

   /// Keeps `value` under `key`, dropping the oldest entry when full.
   pub fn put(&mut self, key: K, value: V) {
      self.entries.retain(|entry| entry.0 != key);
      while self.cap > 0 && self.entries.len() >= self.cap {
         self.entries.pop_front();
      }
      if self.cap > 0 {
         self.entries.push_back((key, value));
      }
   }

   #[cfg_attr(not(test), allow(dead_code))]
   pub fn clear(&mut self) {
      self.entries.clear();
   }

   #[must_use]
   #[cfg_attr(not(test), allow(dead_code))]
   pub fn len(&self) -> usize {
      self.entries.len()
   }

   #[must_use]
   #[cfg_attr(not(test), allow(dead_code))]
   pub fn is_empty(&self) -> bool {
      self.entries.is_empty()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn account(kind: &str, id: &str, name: &str, verified: bool) -> Connection {
      Connection { kind: kind.to_owned(), id: id.to_owned(), name: name.to_owned(), verified }
   }

   #[test]
   fn links_by_platform() {
      assert_eq!(
         target(&account("github", "1", "octo cat", true)),
         Target::Open("https://github.com/octo%20cat".to_owned())
      );
      assert_eq!(
         target(&account("steam", "76561190000000001", "x", false)),
         Target::Open("https://steamcommunity.com/profiles/76561190000000001".to_owned())
      );
      assert_eq!(
         target(&account("mastodon", "1", "@me@example.social", false)),
         Target::Open("https://example.social/@me".to_owned())
      );
   }

   #[test]
   fn xbox_opens_its_page_and_others_copy() {
      assert_eq!(
         target(&account("xbox", "1", "Some Tag", false)),
         Target::Open("https://www.xbox.com/en-US/play/user/Some%20Tag".to_owned())
      );
      assert_eq!(target(&account("battlenet", "1", "Name#1234", false)), Target::Copy("Name#1234".to_owned()));
      assert_eq!(target(&account("mastodon", "1", "broken", false)), Target::Copy("broken".to_owned()));
   }

   #[test]
   fn labels() {
      assert_eq!(label(&account("github", "1", "octo", true), true), "GitHub: octo ✓");
      assert_eq!(label(&account("newthing", "1", "me", false), true), "Newthing: me");
      assert_eq!(label(&account("steam", "1", "me", false), false), "me");
      assert_eq!(summary(&[account("reddit", "1", "a", false), account("xbox", "2", "b", true)]), "Reddit: a\nXbox: b ✓");
   }

   #[test]
   fn sizes() {
      assert_eq!(icon_size(32.0), 32);
      assert_eq!(icon_size(0.0), 1);
      assert_eq!(icon_size(9999.0), 256);
      assert_eq!(icon_size(f64::NAN), 32);
   }

   #[test]
   fn icons() {
      assert!(icon_url("github").is_some_and(|url| url.ends_with("/github.svg")));
      assert_eq!(icon_url("unknown"), None);
   }

   #[test]
   fn cache_is_capped() {
      let mut cache = Capped::new(2);
      cache.put(1, "a");
      cache.put(2, "b");
      cache.put(3, "c");
      assert_eq!(cache.len(), 2);
      assert_eq!(cache.get(&1), None);
      cache.put(2, "B");
      assert_eq!(cache.get(&2), Some(&"B"));
      assert_eq!(cache.len(), 2);
      cache.clear();
      assert!(cache.is_empty());
   }
}
