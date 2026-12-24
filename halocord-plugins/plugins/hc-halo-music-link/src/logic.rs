//! Finding the song link `/musiclink` was given and writing the message it
//! posts, with no Sunbird calls, so it tests on the host.

/// Halo's SongLink services, in his order, each on (the Services setting's default).
#[cfg(test)]
pub const DEFAULT_SERVICES: &str = "amazonMusic, spotify, itunes, appleMusic, youtube, youtubeMusic, google, \
                                    googleMusic, pandora, deezer, tidal, amazonStore, soundcloud, napster, \
                                    yandex, spinrilla, audius, audiomack, anghami, boomplay, bandcamp";

/// Discord's longest message.
pub const MESSAGE_LIMIT: usize = 2000;

const HOSTS: &[&str] = &[
   "open.spotify.com/",
   "spotify.link/",
   "music.apple.com/",
   "itunes.apple.com/",
   "tidal.com/",
   "listen.tidal.com/",
   "music.youtube.com/",
   "youtube.com/watch",
   "youtu.be/",
   "deezer.com/",
   "deezer.page.link/",
   "soundcloud.com/",
   "music.amazon.",
   "song.link/",
   "album.link/",
   "pandora.com/",
];

/// The first music service link in `text`, without Spotify's `si` (who shared it).
#[must_use]
pub fn song_link(text: &str) -> Option<String> {
   text.split(|c: char| c.is_whitespace() || c == '<' || c == '>').find_map(|word| {
      let start = word.find("https://")?;
      let link = word[start..].trim_end_matches(['.', ',', '!', '?', ')', '*', '_', '~', '|']);
      let rest = &link["https://".len()..];
      let rest = rest.strip_prefix("www.").or_else(|| rest.strip_prefix("m.")).unwrap_or(rest);
      HOSTS.iter().any(|host| rest.starts_with(host)).then(|| without_share_id(link))
   })
}

/// `link` without a `si` query pair.
fn without_share_id(link: &str) -> String {
   let Some((base, query)) = link.split_once('?') else {
      return link.to_owned();
   };
   let kept: Vec<&str> = query.split('&').filter(|pair| !pair.starts_with("si=") && !pair.is_empty()).collect();
   if kept.is_empty() { base.to_owned() } else { format!("{base}?{}", kept.join("&")) }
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

/// The JSON song.link's page carries its links in (`props.pageProps.pageData.sections`).
#[must_use]
pub fn page_data(html: &str) -> Option<&str> {
   let start = html.find(DATA_START)? + DATA_START.len();
   let length = html[start..].find("</script>")?;
   Some(&html[start..start + length])
}

/// The service keys in a comma list, in order, without blanks or repeats.
#[must_use]
pub fn services(list: &str) -> Vec<String> {
   let mut out: Vec<String> = Vec::new();
   for key in list.split([',', ' ', '\n']).map(str::trim).filter(|key| !key.is_empty()) {
      if !out.iter().any(|seen| seen.eq_ignore_ascii_case(key)) {
         out.push(key.to_owned());
      }
   }
   out
}

/// A readable name for one of song.link's service keys.
#[must_use]
pub fn service_name(key: &str) -> String {
   match key {
      "spotify" => "Spotify",
      "appleMusic" => "Apple Music",
      "itunes" => "iTunes",
      "tidal" => "TIDAL",
      "youtube" => "YouTube",
      "youtubeMusic" => "YouTube Music",
      "deezer" => "Deezer",
      "soundcloud" => "SoundCloud",
      "amazonMusic" => "Amazon Music",
      "amazonStore" => "Amazon Store",
      "pandora" => "Pandora",
      "napster" => "Napster",
      "yandex" => "Yandex Music",
      "anghami" => "Anghami",
      "boomplay" => "Boomplay",
      "audiomack" => "Audiomack",
      "audius" => "Audius",
      "bandcamp" => "Bandcamp",
      "google" => "Google",
      "googleMusic" => "Google Music",
      "spinrilla" => "Spinrilla",
      other => return other.to_owned(),
   }
   .to_owned()
}

/// The message `/musiclink` posts: the song's link, then a line per service in `wanted`'s order
/// that song.link found (`found`, each key with its link), each link in `<>` so only the song's
/// own link embeds. Lines past Discord's limit are left off.
#[must_use]
pub fn message(link: &str, found: &[(String, String)], wanted: &[String]) -> String {
   let mut text = link.to_owned();
   for key in wanted {
      let Some((key, url)) = found.iter().find(|(found, _)| found.eq_ignore_ascii_case(key)) else {
         continue;
      };
      let line = format!("\n{}: <{url}>", service_name(key));
      if text.chars().count() + line.chars().count() > MESSAGE_LIMIT {
         break;
      }
      text.push_str(&line);
   }
   text
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_the_song_link() {
      assert_eq!(
         song_link("listen <https://open.spotify.com/track/abc?si=123&context=x>!").as_deref(),
         Some("https://open.spotify.com/track/abc?context=x")
      );
      assert_eq!(song_link("https://open.spotify.com/track/abc?si=1").as_deref(), Some("https://open.spotify.com/track/abc"));
      assert_eq!(song_link("https://www.tidal.com/browse/track/9.").as_deref(), Some("https://www.tidal.com/browse/track/9"));
      assert_eq!(
         song_link("see https://example.com then https://music.youtube.com/watch?v=x").as_deref(),
         Some("https://music.youtube.com/watch?v=x")
      );
      assert!(song_link("https://example.com/track").is_none());
      assert!(song_link("no link").is_none());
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
   fn reads_the_service_list() {
      assert_eq!(services(" spotify,tidal ,, Spotify\nappleMusic"), vec!["spotify", "tidal", "appleMusic"]);
      assert_eq!(services(DEFAULT_SERVICES).len(), 21);
   }

   #[test]
   fn message_follows_the_chosen_order() {
      let found = vec![
         ("tidal".to_owned(), "https://tidal.com/t/1".to_owned()),
         ("spotify".to_owned(), "https://open.spotify.com/track/1".to_owned()),
         ("deezer".to_owned(), "https://deezer.com/t/1".to_owned()),
      ];
      let wanted = services("spotify, appleMusic, tidal");
      assert_eq!(
         message("https://open.spotify.com/track/1", &found, &wanted),
         "https://open.spotify.com/track/1\nSpotify: <https://open.spotify.com/track/1>\nTIDAL: <https://tidal.com/t/1>"
      );
   }

   #[test]
   fn message_stays_under_the_limit() {
      let long = format!("https://x.com/{}", "a".repeat(900));
      let found: Vec<(String, String)> = ["spotify", "tidal", "deezer"].iter().map(|key| ((*key).to_owned(), long.clone())).collect();
      let text = message("https://open.spotify.com/track/1", &found, &services("spotify, tidal, deezer"));
      assert!(text.chars().count() <= MESSAGE_LIMIT);
      assert_eq!(text.lines().count(), 3);
   }
}
