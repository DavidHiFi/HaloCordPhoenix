//! Which links in a message open in an app, and the app link each becomes, with no Sunbird calls,
//! so it tests on the host.

/// The apps a web link can open in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
   Spotify,
   Tidal,
   AppleMusic,
   Deezer,
   Steam,
   /// A `discord.com/channels/...` link, which Halo's Sunbird opens in itself.
   Sunbird,
}

impl App {
   pub const ALL: [Self; 6] = [Self::Spotify, Self::Tidal, Self::AppleMusic, Self::Deezer, Self::Steam, Self::Sunbird];

   #[must_use]
   pub const fn name(self) -> &'static str {
      match self {
         Self::Spotify => "Spotify",
         Self::Tidal => "TIDAL",
         Self::AppleMusic => "Apple Music",
         Self::Deezer => "Deezer",
         Self::Steam => "Steam",
         Self::Sunbird => "HaloCord",
      }
   }
}

/// One link found in a message: the web link as written and the link its app opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
   pub app: App,
   pub web: String,
   pub app_link: String,
}

/// The web links in `text`: words starting `https://` or `http://`, without the `<` `>` that keep
/// a link's preview off, and without trailing punctuation that ends a sentence.
#[must_use]
pub fn web_links(text: &str) -> Vec<&str> {
   let mut found = Vec::new();
   let mut rest = text;
   while let Some(at) = find_scheme(rest) {
      let tail = &rest[at..];
      let end = tail
         .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '|'))
         .unwrap_or(tail.len());
      let link = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '*', '_', '~', '\'']);
      if link.len() > "https://".len() {
         found.push(link);
      }
      rest = &tail[end.max(1)..];
   }
   found
}

fn find_scheme(text: &str) -> Option<usize> {
   let lower = text.to_ascii_lowercase();
   match (lower.find("https://"), lower.find("http://")) {
      (Some(a), Some(b)) => Some(a.min(b)),
      (a, b) => a.or(b),
   }
}

/// The host (lowercase, without `www.`) and the path segments of a web link, before any `?` or
/// `#`.
fn split(url: &str) -> Option<(String, Vec<&str>)> {
   let (_, rest) = url.split_once("://")?;
   let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
   if host.contains(['@', ':']) || host.is_empty() {
      return None;
   }
   let host = host.to_ascii_lowercase();
   let host = host.strip_prefix("www.").map(str::to_owned).unwrap_or(host);
   let path = path.split(['?', '#']).next().unwrap_or("");
   Some((host, path.split('/').filter(|part| !part.is_empty()).collect()))
}

fn id_like(part: &str) -> bool {
   !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// The app link for one web link, or none when it is not one of these apps'.
#[must_use]
pub fn app_link(url: &str) -> Option<Found> {
   let (host, mut parts) = split(url)?;
   // The web page as https, for the browser when the app link is refused.
   let web = match url.get(.."http://".len()) {
      Some(start) if start.eq_ignore_ascii_case("http://") => format!("https://{}", &url["http://".len()..]),
      _ => url.to_owned(),
   };
   let found = |app, app_link: String| Some(Found { app, web: web.clone(), app_link });
   match host.as_str() {
      "open.spotify.com" => {
         if parts.first().is_some_and(|first| first.starts_with("intl-")) {
            parts.remove(0);
         }
         let [kind, id, ..] = parts[..] else { return None };
         let known = ["track", "album", "artist", "playlist", "episode", "show", "user"];
         if !(known.contains(&kind) && id_like(id)) {
            return None;
         }
         found(App::Spotify, format!("spotify:{kind}:{id}"))
      },
      "tidal.com" | "listen.tidal.com" => {
         if parts.first() == Some(&"browse") {
            parts.remove(0);
         }
         let [kind, id, ..] = parts[..] else { return None };
         let known = ["track", "album", "artist", "playlist", "video", "mix"];
         if !(known.contains(&kind) && id_like(id)) {
            return None;
         }
         found(App::Tidal, format!("tidal://{kind}/{id}"))
      },
      "music.apple.com" | "geo.music.apple.com" => {
         let path = parts.join("/");
         if !(!path.is_empty() && parts.iter().all(|part| id_like(part))) {
            return None;
         }
         let query = url.split_once('?').map(|(_, query)| query).filter(|query| query.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'=' | b'&' | b'-' | b'_' | b'.')));
         let query = query.map(|query| format!("?{query}")).unwrap_or_default();
         found(App::AppleMusic, format!("music://music.apple.com/{path}{query}"))
      },
      "deezer.com" => {
         if parts.first().is_some_and(|first| first.len() == 2) {
            parts.remove(0);
         }
         let [kind, id, ..] = parts[..] else { return None };
         let known = ["track", "album", "artist", "playlist", "show", "episode"];
         if !(known.contains(&kind) && id.bytes().all(|byte| byte.is_ascii_digit()) && !id.is_empty()) {
            return None;
         }
         found(App::Deezer, format!("deezer://www.deezer.com/{kind}/{id}"))
      },
      "store.steampowered.com" | "steamcommunity.com" | "help.steampowered.com" => {
         // Steam's own browser opens the page as written; the link is passed whole, so it must not
         // carry anything a shell or URL parser would read differently.
         if !url.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
         }
         found(App::Steam, format!("steam://openurl/{web}"))
      },
      "discord.com" | "ptb.discord.com" | "canary.discord.com" | "discordapp.com" => {
         let [first, place, channel, ref rest @ ..] = parts[..] else { return None };
         let numeric = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
         let channel_link = first == "channels"
            && (place == "@me" || numeric(place))
            && numeric(channel)
            && rest.len() <= 1
            && rest.iter().all(|message| numeric(message));
         if !channel_link {
            return None;
         }
         // Sunbird's open-link patch (#5) takes the https link itself and opens it in Discord.
         found(App::Sunbird, format!("https://discord.com/{}", parts.join("/")))
      },
      _ => None,
   }
}

/// The links in `text` that open in `app`, first first, each once.
#[must_use]
pub fn links_for(text: &str, app: App) -> Vec<Found> {
   let mut found: Vec<Found> = Vec::new();
   for link in web_links(text) {
      if let Some(hit) = app_link(link).filter(|hit| hit.app == app)
         && !found.iter().any(|seen| seen.app_link == hit.app_link)
      {
         found.push(hit);
      }
   }
   found
}

/// The channel a `https://discord.com/channels/<guild or @me>/<channel>[/<message>]` link names.
#[must_use]
pub fn channel_of(link: &str) -> Option<u64> {
   let (_, parts) = split(link)?;
   match parts[..] {
      ["channels", _, channel, ..] => channel.parse().ok(),
      _ => None,
   }
}

/// Channel types a Discord link may open: text, DM, group DM, announcement (opening a voice
/// channel's chat may join its call).
#[must_use]
pub const fn safe_channel(kind: u64) -> bool {
   matches!(kind, 0 | 1 | 3 | 5)
}

/// Whether Sunbird's version names Halo's private build (`...-halo` or `...-halo<digits>`), whose
/// open-link patch takes app links and opens `discord.com/channels` links in Discord.
#[must_use]
pub fn private_build(version: &str) -> bool {
   version.rsplit('-').next().is_some_and(|last| {
      last.strip_prefix("halo").is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   fn one(url: &str) -> Option<(App, String)> {
      app_link(url).map(|found| (found.app, found.app_link))
   }

   #[test]
   fn spotify_links() {
      assert_eq!(one("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC?si=abc"), Some((App::Spotify, "spotify:track:4uLU6hMCjMI75M1A2tKUQC".into())));
      assert_eq!(one("https://open.spotify.com/intl-de/album/1A2B"), Some((App::Spotify, "spotify:album:1A2B".into())));
      assert_eq!(one("https://open.spotify.com/"), None);
      assert_eq!(one("https://open.spotify.com/genre/x"), None);
      assert_eq!(one("https://open.spotify.com.evil.example/track/1"), None);
   }

   #[test]
   fn tidal_links() {
      assert_eq!(one("https://tidal.com/browse/track/12345"), Some((App::Tidal, "tidal://track/12345".into())));
      assert_eq!(one("https://listen.tidal.com/album/99/"), Some((App::Tidal, "tidal://album/99".into())));
      assert_eq!(one("https://tidal.com/u/someone"), None);
   }

   #[test]
   fn apple_music_and_deezer_links() {
      assert_eq!(one("https://music.apple.com/us/album/name/123?i=456"), Some((App::AppleMusic, "music://music.apple.com/us/album/name/123?i=456".into())));
      assert_eq!(one("https://www.deezer.com/en/track/3135556"), Some((App::Deezer, "deezer://www.deezer.com/track/3135556".into())));
      assert_eq!(one("https://deezer.com/album/302127"), Some((App::Deezer, "deezer://www.deezer.com/album/302127".into())));
      assert_eq!(one("https://deezer.page.link/abc"), None, "short links need the browser to resolve");
   }

   #[test]
   fn steam_links() {
      assert_eq!(one("https://store.steampowered.com/app/620/Portal_2/"), Some((App::Steam, "steam://openurl/https://store.steampowered.com/app/620/Portal_2/".into())));
      assert_eq!(one("http://steamcommunity.com/id/someone"), Some((App::Steam, "steam://openurl/https://steamcommunity.com/id/someone".into())));
      assert_eq!(one("https://steampowered.com.evil.example/app/1"), None);
   }

   #[test]
   fn discord_channel_links() {
      assert_eq!(one("https://discord.com/channels/1/2"), Some((App::Sunbird, "https://discord.com/channels/1/2".into())));
      assert_eq!(one("https://ptb.discord.com/channels/@me/2/3"), Some((App::Sunbird, "https://discord.com/channels/@me/2/3".into())));
      assert_eq!(one("https://discord.com/channels/1"), None);
      assert_eq!(one("https://discord.com/channels/1/2/3/4"), None);
      assert_eq!(one("https://discord.com/invite/abc"), None);
      assert_eq!(one("https://user@discord.com/channels/1/2"), None);
   }

   #[test]
   fn finds_links_in_text() {
      let text = "listen <https://open.spotify.com/track/A1> and https://open.spotify.com/track/A1, \
                  also (https://tidal.com/browse/track/5). Steam: https://store.steampowered.com/app/1!";
      assert_eq!(web_links(text), vec![
         "https://open.spotify.com/track/A1",
         "https://open.spotify.com/track/A1",
         "https://tidal.com/browse/track/5",
         "https://store.steampowered.com/app/1",
      ]);
      assert_eq!(links_for(text, App::Spotify).len(), 1, "the same track once");
      assert_eq!(links_for(text, App::Tidal)[0].app_link, "tidal://track/5");
      assert!(links_for(text, App::Deezer).is_empty());
      assert!(links_for("no links here", App::Steam).is_empty());
      assert!(links_for("HTTPS://OPEN.SPOTIFY.COM/track/Z", App::Spotify).len() == 1);
   }

   #[test]
   fn browser_fallback_is_https() {
      let found = app_link("http://store.steampowered.com/app/620").unwrap();
      assert_eq!(found.web, "https://store.steampowered.com/app/620");
      assert_eq!(found.app_link, "steam://openurl/https://store.steampowered.com/app/620");
      assert_eq!(app_link("HTTP://open.spotify.com/track/A").unwrap().web, "https://open.spotify.com/track/A");
      assert_eq!(app_link("https://tidal.com/browse/track/5").unwrap().web, "https://tidal.com/browse/track/5");
   }

   #[test]
   fn discord_link_channels() {
      let link = app_link("https://ptb.discord.com/channels/1/22/333").unwrap().app_link;
      assert_eq!(channel_of(&link), Some(22));
      assert_eq!(channel_of("https://discord.com/channels/@me/44"), Some(44));
      assert_eq!(channel_of("https://discord.com/invite/x"), None);
      assert!(safe_channel(0) && safe_channel(1) && safe_channel(3) && safe_channel(5));
      assert!(!safe_channel(2) && !safe_channel(13) && !safe_channel(11) && !safe_channel(15));
   }

   #[test]
   fn private_build_only_for_halo_versions() {
      assert!(private_build("2026.12.10.1147-771cf46b-halo"));
      assert!(private_build("2026.12.10.0000-halo1"));
      assert!(!private_build("2026.12.10.1147-771cf46b9"));
      assert!(!private_build(""));
   }
}
