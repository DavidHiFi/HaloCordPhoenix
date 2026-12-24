//! Profile Badges' plain logic: dates from ids, the badges' words, connected accounts' logos and
//! pages, and the badge JSON Discord's profile carries.

/// Discord's epoch, 2015-01-01, in milliseconds since the Unix epoch.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// When the account `id` was made, in milliseconds since the Unix epoch.
#[must_use]
pub const fn created_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// Whole days from `from` to `to` (milliseconds), none when `to` is before `from`.
#[must_use]
pub const fn days_between(from: u64, to: u64) -> u64 {
   to.saturating_sub(from) / DAY_MS
}

/// `count` with commas between thousands.
#[must_use]
pub fn thousands(count: u64) -> String {
   let digits = count.to_string();
   let mut out = String::with_capacity(digits.len() + digits.len() / 3);
   for (index, digit) in digits.chars().enumerate() {
      if index > 0 && (digits.len() - index).is_multiple_of(3) {
         out.push(',');
      }
      out.push(digit);
   }
   out
}

/// "today", "1 day ago" or "N days ago".
#[must_use]
pub fn ago(days: u64) -> String {
   match days {
      0 => "today".to_owned(),
      1 => "1 day ago".to_owned(),
      count => format!("{} days ago", thousands(count)),
   }
}

/// The civil date and time of `ms` milliseconds since the Unix epoch (already moved to local
/// time): year, month (1-12), day, hour, minute.
#[must_use]
pub fn civil(ms: i64) -> (i64, u32, u32, u32, u32) {
   let seconds = ms.div_euclid(1000);
   let days = seconds.div_euclid(86_400);
   let of_day = seconds.rem_euclid(86_400);
   // Howard Hinnant's days-to-civil.
   let shifted = days + 719_468;
   let era = shifted.div_euclid(146_097);
   let day_of_era = shifted.rem_euclid(146_097);
   let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_index = (5 * day_of_year + 2) / 153;
   let day = day_of_year - (153 * month_index + 2) / 5 + 1;
   let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
   let year = year_of_era + era * 400 + i64::from(month <= 2);
   let to_u32 = |value: i64| u32::try_from(value).unwrap_or(0);
   (year, to_u32(month), to_u32(day), to_u32(of_day / 3600), to_u32(of_day % 3600 / 60))
}

/// "Mar 4, 2019 at 2:32 PM" for `ms`, in local time when `offset` (seconds east of UTC) is known,
/// else in UTC with " UTC" after it.
#[must_use]
pub fn when(ms: u64, offset: Option<i32>) -> String {
   let local = i64::try_from(ms).unwrap_or(i64::MAX) + i64::from(offset.unwrap_or(0)) * 1000;
   let (year, month, day, hour, minute) = civil(local);
   let (hour12, half) = match hour {
      0 => (12, "AM"),
      1..=11 => (hour, "AM"),
      12 => (12, "PM"),
      _ => (hour - 12, "PM"),
   };
   let name = MONTHS[(month.clamp(1, 12) - 1) as usize];
   let zone = if offset.is_some() { "" } else { " UTC" };
   format!("{name} {day}, {year} at {hour12}:{minute:02} {half}{zone}")
}

/// The Account Created badge's tooltip.
#[must_use]
pub fn created_text(id: u64, now: u64, offset: Option<i32>) -> String {
   let made = created_ms(id);
   format!("Account created {} ({})", when(made, offset), ago(days_between(made, now)))
}

/// Whether the account `id` is younger than `days` days at `now`.
#[must_use]
pub const fn is_new(id: u64, now: u64, days: u64) -> bool {
   days > 0 && days_between(created_ms(id), now) < days
}

/// The new account badge's tooltip.
#[must_use]
pub fn new_text(id: u64, now: u64) -> String {
   let days = days_between(created_ms(id), now);
   if days == 0 { "New account: made today".to_owned() } else { format!("New account: made {}", ago(days)) }
}

/// Whether a leave event belongs to the server or call currently recorded for the user.
#[must_use]
pub fn remove_voice(current: Option<Option<u64>>, event_guild: Option<u64>) -> bool {
   current == Some(event_guild)
}

/// The In voice badge's tooltip, from the channel's name when it is known.
#[must_use]
pub fn voice_text(channel: Option<&str>) -> String {
   match channel.map(str::trim).filter(|name| !name.is_empty()) {
      Some(name) => format!("In voice: #{name}"),
      None => "In a voice channel".to_owned(),
   }
}

/// A linked account's service: its name, its Simple Icons logo name (none where Simple Icons has
/// no logo for it) and the site its icon comes from. None for a service this plugin doesn't know.
/// Domains have no site of their own here: the plugin shows a globe for them.
#[must_use]
pub const fn service(kind: &str) -> Option<(&'static str, Option<&'static str>, &'static str)> {
   Some(match kind.as_bytes() {
      b"amazon-music" => ("Amazon Music", None, "music.amazon.com"),
      b"battlenet" => ("Battle.net", Some("battledotnet"), "battle.net"),
      b"bluesky" => ("Bluesky", Some("bluesky"), "bsky.app"),
      b"bungie" => ("Bungie.net", Some("bungie"), "bungie.net"),
      b"crunchyroll" => ("Crunchyroll", Some("crunchyroll"), "crunchyroll.com"),
      b"domain" => ("Domain", None, ""),
      b"ebay" => ("eBay", Some("ebay"), "ebay.com"),
      b"epicgames" => ("Epic Games", Some("epicgames"), "epicgames.com"),
      b"facebook" => ("Facebook", Some("facebook"), "facebook.com"),
      b"github" => ("GitHub", Some("github"), "github.com"),
      b"instagram" => ("Instagram", Some("instagram"), "instagram.com"),
      b"leagueoflegends" => ("League of Legends", Some("leagueoflegends"), "leagueoflegends.com"),
      b"mastodon" => ("Mastodon", Some("mastodon"), "joinmastodon.org"),
      b"paypal" => ("PayPal", Some("paypal"), "paypal.com"),
      b"playstation" | b"playstation-stg" => ("PlayStation", Some("playstation"), "playstation.com"),
      b"reddit" => ("Reddit", Some("reddit"), "reddit.com"),
      b"riotgames" => ("Riot Games", Some("riotgames"), "riotgames.com"),
      b"roblox" => ("Roblox", Some("roblox"), "roblox.com"),
      b"soundcloud" => ("SoundCloud", Some("soundcloud"), "soundcloud.com"),
      b"spotify" => ("Spotify", Some("spotify"), "spotify.com"),
      b"steam" => ("Steam", Some("steam"), "steampowered.com"),
      b"tiktok" => ("TikTok", Some("tiktok"), "tiktok.com"),
      b"twitch" => ("Twitch", Some("twitch"), "twitch.tv"),
      b"twitter" | b"twitter_legacy" => ("X", Some("x"), "x.com"),
      b"xbox" => ("Xbox", None, "xbox.com"),
      b"youtube" => ("YouTube", Some("youtube"), "youtube.com"),
      _ => return None,
   })
}

/// Where a connection's icon comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
   /// Simple Icons' logo, drawn in Discord's light text colour (an SVG).
   Logos,
   /// The service's own site icon, as Google's favicon service has it (a PNG).
   Sites,
}

/// The icon address for a service: its logo, or its site icon where there is no logo or site
/// icons were picked. None when it has neither (domains).
#[must_use]
pub fn icon_url(source: Source, logo: Option<&str>, site: &str) -> Option<String> {
   match (source, logo) {
      (Source::Logos, Some(logo)) => Some(format!("https://cdn.simpleicons.org/{logo}/dbdee1")),
      _ if site.is_empty() => None,
      _ => Some(format!(
         "https://t3.gstatic.com/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url=https://{site}&size=64"
      )),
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

/// The page of a linked account, for the services whose pages can be found from it.
#[must_use]
pub fn account_url(kind: &str, id: &str, name: &str) -> Option<String> {
   let (id, user) = (encode(id), encode(name));
   Some(match kind {
      "bluesky" => format!("https://bsky.app/profile/{id}"),
      "domain" if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')) => {
         format!("https://{name}")
      },
      "ebay" => format!("https://www.ebay.com/usr/{user}"),
      "github" => format!("https://github.com/{user}"),
      "instagram" => format!("https://www.instagram.com/{user}"),
      "reddit" => format!("https://www.reddit.com/u/{user}"),
      "roblox" => format!("https://www.roblox.com/users/{id}/profile"),
      "soundcloud" => format!("https://soundcloud.com/{user}"),
      "spotify" => format!("https://open.spotify.com/user/{id}"),
      "steam" => format!("https://steamcommunity.com/profiles/{id}"),
      "tiktok" => format!("https://www.tiktok.com/@{user}"),
      "twitch" => format!("https://www.twitch.tv/{user}"),
      "twitter" | "twitter_legacy" => format!("https://x.com/{user}"),
      "youtube" => format!("https://www.youtube.com/channel/{id}"),
      _ => return None,
   })
}

/// A connection badge's tooltip.
#[must_use]
pub fn connection_text(service: &str, name: &str, verified: bool) -> String {
   let name = name.trim();
   let tick = if verified { " ✓" } else { "" };
   if name.is_empty() { format!("{service}{tick}") } else { format!("{service}: {name}{tick}") }
}

/// A badge icon Desktop Sunbird fetches from `url` (https only): `phx_u_` and the URL's bytes in
/// hex.
#[must_use]
pub fn badge_icon(url: &str) -> String {
   let mut icon = String::from("phx_u_");
   for byte in url.bytes() {
      icon.push_str(&format!("{byte:02x}"));
   }
   icon
}

/// `text` as a JSON string.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// One profile badge's JSON: its id, tooltip, icon and, when set, the page it opens.
#[must_use]
pub fn badge(id: &str, description: &str, icon: &str, link: Option<&str>) -> String {
   let link = link.map(|link| format!(",\"link\":{}", quoted(link))).unwrap_or_default();
   format!("{{\"id\":{},\"description\":{},\"icon\":{}{link}}}", quoted(id), quoted(description), quoted(icon))
}

/// The badges list with `ours` after `theirs` (each a badge's JSON), skipping any of ours whose id
/// is already there.
#[must_use]
pub fn merged(theirs: &[String], ours: &[(String, String)]) -> String {
   let mut items = theirs.to_vec();
   for (id, entry) in ours {
      let marker = format!("\"id\":{}", quoted(id));
      if !theirs.iter().any(|item| item.contains(&marker)) {
         items.push(entry.clone());
      }
   }
   format!("[{}]", items.join(","))
}

/// The user a `/users/{id}/profile` path names; `me` stands for `@me`.
#[must_use]
pub fn profile_user(path: &str, me: Option<u64>) -> Option<u64> {
   let path = path.split(['?', '#']).next()?;
   let (id, tail) = path.strip_prefix("/users/")?.split_once('/')?;
   if tail != "profile" {
      return None;
   }
   if id == "@me" { me } else { id.parse().ok() }
}

/// The key Phoenix's cache files a server channel under.
#[must_use]
pub fn channel_key(guild: u64, channel: u64) -> String {
   format!("{guild:020}:{channel:020}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn voice_leave_only_removes_the_matching_server_or_call() {
      assert!(remove_voice(Some(Some(1)), Some(1)));
      assert!(!remove_voice(Some(Some(2)), Some(1)));
      assert!(remove_voice(Some(None), None));
      assert!(!remove_voice(Some(Some(1)), None));
      assert!(!remove_voice(None, None));
   }

   // Made-up ids: 175928847299117063 is the id Discord's own docs use as an example.
   const DOCS_ID: u64 = 175_928_847_299_117_063;

   #[test]
   fn ids_carry_their_date() {
      assert_eq!(created_ms(DOCS_ID), 1_462_015_105_796);
      assert_eq!(when(created_ms(DOCS_ID), Some(0)), "Apr 30, 2016 at 11:18 AM");
      assert_eq!(when(created_ms(DOCS_ID), None), "Apr 30, 2016 at 11:18 AM UTC");
      // Seven hours west of UTC, as the Pacific coast in summer.
      assert_eq!(when(created_ms(DOCS_ID), Some(-7 * 3600)), "Apr 30, 2016 at 4:18 AM");
      assert_eq!(when(0, Some(0)), "Jan 1, 1970 at 12:00 AM");
      assert_eq!(when(951_782_400_000, Some(0)), "Feb 29, 2000 at 12:00 AM");
      assert_eq!(when(1_798_761_540_000, Some(0)), "Dec 31, 2026 at 11:59 PM");
   }

   #[test]
   fn days_read_well() {
      assert_eq!(thousands(0), "0");
      assert_eq!(thousands(999), "999");
      assert_eq!(thousands(1000), "1,000");
      assert_eq!(thousands(1_234_567), "1,234,567");
      assert_eq!(ago(0), "today");
      assert_eq!(ago(1), "1 day ago");
      assert_eq!(ago(2473), "2,473 days ago");
      let now = created_ms(DOCS_ID) + 10 * DAY_MS + 5;
      assert_eq!(created_text(DOCS_ID, now, Some(0)), "Account created Apr 30, 2016 at 11:18 AM (10 days ago)");
   }

   #[test]
   fn new_accounts_are_young_ones() {
      let made = created_ms(DOCS_ID);
      assert!(is_new(DOCS_ID, made + 3 * DAY_MS, 30));
      assert!(!is_new(DOCS_ID, made + 30 * DAY_MS, 30));
      assert!(!is_new(DOCS_ID, made, 0));
      assert_eq!(new_text(DOCS_ID, made + 1000), "New account: made today");
      assert_eq!(new_text(DOCS_ID, made + 3 * DAY_MS), "New account: made 3 days ago");
   }

   #[test]
   fn voice_names_the_channel() {
      assert_eq!(voice_text(Some("General")), "In voice: #General");
      assert_eq!(voice_text(Some("  ")), "In a voice channel");
      assert_eq!(voice_text(None), "In a voice channel");
   }

   #[test]
   fn connections_have_logos_and_pages() {
      assert_eq!(service("github"), Some(("GitHub", Some("github"), "github.com")));
      assert_eq!(service("twitter_legacy").map(|found| found.0), Some("X"));
      assert_eq!(service("myspace"), None);
      assert_eq!(icon_url(Source::Logos, Some("github"), "github.com").as_deref(), Some("https://cdn.simpleicons.org/github/dbdee1"));
      assert!(icon_url(Source::Sites, Some("github"), "github.com").is_some_and(|url| url.ends_with("url=https://github.com&size=64")));
      assert!(icon_url(Source::Logos, None, "xbox.com").is_some_and(|url| url.ends_with("url=https://xbox.com&size=64")));
      assert_eq!(icon_url(Source::Logos, None, ""), None);
      assert_eq!(account_url("github", "1", "some one"), Some("https://github.com/some%20one".to_owned()));
      assert_eq!(account_url("steam", "7656", "x"), Some("https://steamcommunity.com/profiles/7656".to_owned()));
      assert_eq!(account_url("domain", "", "example.com"), Some("https://example.com".to_owned()));
      assert_eq!(account_url("domain", "", "evil.com/x?y"), None);
      assert_eq!(account_url("xbox", "1", "x"), None);
      assert_eq!(connection_text("GitHub", "octo", true), "GitHub: octo ✓");
      assert_eq!(connection_text("Xbox", "", false), "Xbox");
   }

   #[test]
   fn badges_are_json() {
      assert_eq!(badge_icon("https://a"), "phx_u_68747470733a2f2f61");
      assert_eq!(quoted("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
      assert_eq!(badge("x", "Hi", "phx_u_00", None), "{\"id\":\"x\",\"description\":\"Hi\",\"icon\":\"phx_u_00\"}");
      assert_eq!(
         badge("x", "Hi", "phx_u_00", Some("https://b")),
         "{\"id\":\"x\",\"description\":\"Hi\",\"icon\":\"phx_u_00\",\"link\":\"https://b\"}"
      );
   }

   #[test]
   fn ours_go_after_theirs_once() {
      let theirs = vec!["{\"id\":\"premium\"}".to_owned(), "{\"id\":\"a\"}".to_owned()];
      let ours = vec![("a".to_owned(), "{\"id\":\"a\",\"x\":1}".to_owned()), ("b".to_owned(), "{\"id\":\"b\"}".to_owned())];
      assert_eq!(merged(&theirs, &ours), "[{\"id\":\"premium\"},{\"id\":\"a\"},{\"id\":\"b\"}]");
      assert_eq!(merged(&[], &[]), "[]");
   }

   #[test]
   fn profile_paths_name_their_user() {
      assert_eq!(profile_user("/users/123/profile", None), Some(123));
      assert_eq!(profile_user("/users/123/profile?with_mutual_guilds=true&guild_id=9", None), Some(123));
      assert_eq!(profile_user("/users/@me/profile", Some(5)), Some(5));
      assert_eq!(profile_user("/users/123/profiles", None), None);
      assert_eq!(profile_user("/users/123", None), None);
      assert_eq!(profile_user("/guilds/1/profile", None), None);
      assert_eq!(channel_key(1, 22), "00000000000000000001:00000000000000000022");
   }
}
