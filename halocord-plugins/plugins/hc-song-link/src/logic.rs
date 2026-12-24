//! Finding song links in text and naming the services song.link answers
//! with, with no Sunbird calls, so it tests on the host.

const HOSTS: &[&str] = &[
   "open.spotify.com/",
   "play.spotify.com/",
   "spotify.link/",
   "music.apple.com/",
   "itunes.apple.com/",
   "tidal.com/",
   "listen.tidal.com/",
   "music.youtube.com/",
   "deezer.com/",
   "deezer.page.link/",
   "soundcloud.com/",
   "music.amazon.",
   "song.link/",
   "album.link/",
   "pandora.com/",
];

/// The song links in `text`, in order, without repeats.
#[must_use]
pub fn song_links(text: &str) -> Vec<String> {
   let mut found = Vec::new();
   for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '(' || c == ')') {
      let Some(start) = word.find("https://") else { continue };
      let link = word[start..].trim_end_matches(['.', ',', '!', '?', '|', '*', '_', '~']);
      let rest = &link["https://".len()..];
      let rest = rest.strip_prefix("www.").unwrap_or(rest);
      if HOSTS.iter().any(|host| rest.starts_with(host)) && !found.iter().any(|seen| seen == link) {
         found.push(link.to_owned());
      }
   }
   found
}

/// `text` encoded for a URL query.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// song.link's page for `link`, in `country` when it is two letters. The link goes in
/// percent-encoded: unencoded, song.link redirects to a broken path.
#[must_use]
pub fn page_url(link: &str, country: &str) -> String {
   let mut url = format!("https://song.link/{}", encode(link));
   let country = country.trim();
   if country.len() == 2 && country.bytes().all(|byte| byte.is_ascii_alphabetic()) {
      url.push_str(&format!("?userCountry={}", country.to_ascii_uppercase()));
   }
   url
}

const DATA_START: &str = "<script id=\"__NEXT_DATA__\" type=\"application/json\">";

/// The JSON song.link's page carries its page link and service links in
/// (`props.pageProps.pageData`).
#[must_use]
pub fn page_data(html: &str) -> Option<&str> {
   let start = html.find(DATA_START)? + DATA_START.len();
   let length = html[start..].find("</script>")?;
   Some(&html[start..start + length])
}

/// Song Link's services, in the order their settings and `/musiclink` list them: song.link's key,
/// the name shown, and whether the service has a desktop app song.link can open.
pub const SERVICES: &[(&str, &str, bool)] = &[
   ("amazonMusic", "Amazon Music", false),
   ("spotify", "Spotify", true),
   ("itunes", "iTunes", true),
   ("appleMusic", "Apple Music", true),
   ("youtube", "YouTube", false),
   ("youtubeMusic", "YouTube Music", false),
   ("google", "Google", false),
   ("googleMusic", "Google Music", false),
   ("pandora", "Pandora", false),
   ("deezer", "Deezer", false),
   ("tidal", "Tidal", false),
   ("amazonStore", "Amazon Store", false),
   ("soundcloud", "SoundCloud", false),
   ("napster", "Napster", false),
   ("yandex", "Yandex", false),
   ("spinrilla", "Spinrilla", false),
   ("audius", "Audius", false),
   ("audiomack", "Audiomack", false),
   ("anghami", "Anghami", false),
   ("boomplay", "Boomplay", false),
   ("bandcamp", "Bandcamp", false),
];

/// A readable name for one of song.link's platform keys.
#[must_use]
pub fn service(key: &str) -> String {
   SERVICES
      .iter()
      .find(|(known, ..)| *known == key)
      .map_or(key, |(_, name, _)| name)
      .to_owned()
}

/// The setting `what` (`show` or `native`) of service `key`, like `showSpotify`.
#[must_use]
pub fn setting(what: &str, key: &str) -> String {
   let mut letters = key.chars();
   letters.next().map_or_else(
      || what.to_owned(),
      |first| format!("{what}{}{}", first.to_ascii_uppercase(), letters.as_str()),
   )
}

/// One service's links for a song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
   pub service: String,
   pub url:     String,
   /// The link its desktop app opens, when song.link has one.
   pub native:  Option<String>,
}

/// What song.link found for a link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
   pub title:  Option<String>,
   pub artist: String,
   pub page:   Option<String>,
   pub places: Vec<Place>,
}

/// The desktop app links Sunbird opens.
const APPS: &[&str] = &["spotify:", "music:", "itms:", "tidal:", "deezer:"];

impl Place {
   /// Where a press goes: the app when wanted and possible, else the page.
   #[must_use]
   pub fn target(&self, app: bool) -> &str {
      match &self.native {
         Some(native) if app && APPS.iter().any(|scheme| native.starts_with(scheme)) => native,
         _ => &self.url,
      }
   }
}

/// Whether `link` is one Song Link puts its buttons under: a Spotify track, an Apple Music
/// album or song, a YouTube Music video or a TIDAL track.
#[must_use]
pub fn has_card(link: &str) -> bool {
   let Some(rest) = link.strip_prefix("https://") else { return false };
   let starts = |from: &str| {
      rest
         .strip_prefix(from)
         .and_then(|id| id.chars().next())
         .is_some_and(|first| first.is_ascii_alphanumeric() || first == '-' || first == '_')
   };
   let apple = || {
      let path = rest.strip_prefix("music.apple.com/").or_else(|| rest.strip_prefix("itunes.apple.com/"));
      path
         .and_then(|path| path.split_once('/'))
         .is_some_and(|(country, path)| country.len() == 2 && path.strip_prefix("album/").is_some_and(|id| !id.is_empty()))
   };
   starts("open.spotify.com/track/")
      || starts("play.spotify.com/track/")
      || starts("music.youtube.com/watch?v=")
      || starts("tidal.com/track/")
      || apple()
}

/// `text` with the characters Discord markup gives a meaning escaped.
#[must_use]
pub fn plain(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      if "\\*_~`|[]<>".contains(letter) {
         out.push('\\');
      }
      out.push(letter);
   }
   out
}

/// The markup under a message: the song, then a link for each of `links` (name, address).
#[must_use]
pub fn card(song: &Song, links: &[(String, String)]) -> String {
   let mut card = String::new();
   if let Some(title) = &song.title {
      card = format!("\u{1F3A7} **{} - {}**", plain(title), plain(&song.artist));
   }
   if !links.is_empty() {
      if !card.is_empty() {
         card.push('\n');
      }
      let links: Vec<String> = links
         .iter()
         .map(|(name, url)| format!("[{name}]({})", url.replace(')', "%29").replace(' ', "%20")))
         .collect();
      card.push_str(&links.join(" \u{b7} "));
   }
   card
}

/// What `/musiclink` sends, or nothing when no service has the song.
#[must_use]
pub fn reply(song: &Song, links: &[(String, String)], header: bool) -> Option<String> {
   if links.is_empty() {
      return None;
   }
   let mut lines = Vec::with_capacity(links.len() + 1);
   if let (true, Some(title), false) = (header, &song.title, song.artist.is_empty()) {
      lines.push(format!("### **{title}** \u{2014} *{}*", song.artist));
   }
   lines.extend(links.iter().map(|(name, url)| format!("- [{name}](<{url}>)")));
   Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_links() {
      let text = "listen <https://open.spotify.com/track/abc?si=1> and https://www.tidal.com/track/9. also https://example.com/x https://open.spotify.com/track/abc?si=1";
      assert_eq!(song_links(text), vec![
         "https://open.spotify.com/track/abc?si=1".to_owned(),
         "https://www.tidal.com/track/9".to_owned(),
      ]);
      assert!(song_links("no links").is_empty());
   }

   #[test]
   fn encodes() {
      assert_eq!(encode("https://a.b/c?d=1&e"), "https%3A%2F%2Fa.b%2Fc%3Fd%3D1%26e");
   }

   #[test]
   fn page_addresses() {
      assert_eq!(page_url("https://a.b/c?d=1", "au"), "https://song.link/https%3A%2F%2Fa.b%2Fc%3Fd%3D1?userCountry=AU");
      assert_eq!(page_url("x", "AUS"), "https://song.link/x");
      assert_eq!(page_url("x", "1&"), "https://song.link/x");
   }

   #[test]
   fn finds_the_page_data() {
      let html = r#"<html><script>x</script><script id="__NEXT_DATA__" type="application/json">{"props":{}}</script></html>"#;
      assert_eq!(page_data(html), Some(r#"{"props":{}}"#));
      assert_eq!(page_data("<html></html>"), None);
      assert_eq!(page_data(r#"<script id="__NEXT_DATA__" type="application/json">{"#), None);
   }

   #[test]
   fn names() {
      assert_eq!(service("appleMusic"), "Apple Music");
      assert_eq!(service("newThing"), "newThing");
   }

   #[test]
   fn setting_keys() {
      assert_eq!(setting("show", "youtubeMusic"), "showYoutubeMusic");
      assert_eq!(setting("native", "spotify"), "nativeSpotify");
   }

   #[test]
   fn cards_go_under_the_originals_links() {
      assert!(has_card("https://open.spotify.com/track/abc?si=1"));
      assert!(has_card("https://music.apple.com/au/album/x/123?i=4"));
      assert!(has_card("https://music.youtube.com/watch?v=-ab"));
      assert!(has_card("https://tidal.com/track/9/u"));
      assert!(!has_card("https://open.spotify.com/playlist/abc"));
      assert!(!has_card("https://open.spotify.com/track/"));
      assert!(!has_card("https://music.apple.com/au/playlist/x"));
   }

   fn song() -> Song {
      Song {
         title:  Some("A *song*".to_owned()),
         artist: "Someone".to_owned(),
         page:   None,
         places: Vec::new(),
      }
   }

   #[test]
   fn draws_the_card() {
      let links = [("Spotify".to_owned(), "spotify:track:1".to_owned()), ("Tidal".to_owned(), "https://t/(1)".to_owned())];
      assert_eq!(
         card(&song(), &links),
         "\u{1F3A7} **A \\*song\\* - Someone**\n[Spotify](spotify:track:1) \u{b7} [Tidal](https://t/(1%29)"
      );
      assert_eq!(card(&Song::default(), &[]), "");
   }

   #[test]
   fn writes_the_command_reply() {
      let links = [("Deezer".to_owned(), "https://d".to_owned())];
      assert_eq!(
         reply(&song(), &links, true).as_deref(),
         Some("### **A *song*** \u{2014} *Someone*\n- [Deezer](<https://d>)")
      );
      assert_eq!(reply(&song(), &links, false).as_deref(), Some("- [Deezer](<https://d>)"));
      assert_eq!(reply(&song(), &[], true), None);
   }

   #[test]
   fn apps_open_only_known_links() {
      let mut place = Place {
         service: "spotify".to_owned(),
         url:     "https://open.spotify.com/track/1".to_owned(),
         native:  Some("spotify:track:1".to_owned()),
      };
      assert_eq!(place.target(true), "spotify:track:1");
      assert_eq!(place.target(false), "https://open.spotify.com/track/1");
      place.native = Some("itmss://x".to_owned());
      assert_eq!(place.target(true), "https://open.spotify.com/track/1");
   }
}
