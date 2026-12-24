//! Link parsing, page scraping and song list rules from `@song-spotlight/api`
//! 2.2.0, kept free of Sunbird calls so the host tests can run them.

/// The API's song limit per person.
pub const SONG_LIMIT: usize = 6;
/// The most tracks a list song shows, as the original renders.
pub const LIST_LIMIT: usize = 15;

/// Each service's name, label and song kinds, in the original's order.
pub const SERVICES: [(&str, &str, &[&str]); 4] = [
   ("applemusic", "Apple Music", &[
      "artist", "album", "playlist", "song",
   ]),
   ("soundcloud", "Soundcloud", &["user", "track", "playlist"]),
   ("spotify", "Spotify", &[
      "track", "album", "playlist", "artist",
   ]),
   ("tidal", "Tidal", &["artist", "album", "playlist", "track"]),
];

/// The labels the add-song hint lists, parsers first.
pub const PARSER_LABELS: &str = "song.link, Apple Music, Soundcloud, Spotify, Tidal";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
   pub service: String,
   pub kind:    String,
   pub id:      String,
}

impl Song {
   pub fn new(service: &str, kind: &str, id: &str) -> Self {
      Self {
         service: service.to_owned(),
         kind:    kind.to_owned(),
         id:      id.to_owned(),
      }
   }

   /// The original's `sid`, used as the cache key.
   pub fn sid(&self) -> String {
      format!("{}:{}:{}", self.service, self.kind, self.id)
   }

   pub fn supported(&self) -> bool {
      SERVICES
         .iter()
         .any(|(name, _, kinds)| *name == self.service && kinds.contains(&self.kind.as_str()))
         && !self.id.is_empty()
   }
}

pub fn service_label(service: &str) -> &str {
   SERVICES
      .iter()
      .find(|(name, ..)| *name == service)
      .map_or(service, |(_, label, _)| label)
}

/// Whether a song draws as a list (playlists, albums, artists) or a single
/// track.
pub fn is_list_layout(kind: &str, list_form: Option<bool>) -> bool {
   list_form.unwrap_or(false) || !matches!(kind, "track" | "song")
}

/// A link with the query, hash, port and login removed, as the original's
/// `clean`.
#[derive(Debug, PartialEq, Eq)]
pub struct Link {
   pub cleaned: String,
   pub host:    String,
   pub path:    Vec<String>,
}

pub fn clean(link: &str) -> Option<Link> {
   let link = link.trim();
   let rest = link
      .strip_prefix("https://")
      .or_else(|| link.strip_prefix("http://"))?;
   let end = rest.find(['?', '#']).unwrap_or(rest.len());
   let rest = &rest[..end];
   let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
   let host = authority.rsplit('@').next()?;
   let host = host.split(':').next()?.to_ascii_lowercase();
   if host.is_empty() {
      return None;
   }
   let path = path.trim_end_matches('/');
   let segments = path
      .split('/')
      .filter(|segment| !segment.is_empty())
      .map(str::to_owned)
      .collect();
   Some(Link {
      cleaned: format!("https://{host}{path}"),
      host,
      path: segments,
   })
}

/// What a link needs next to become a song. Each service checks the song
/// exists over the network before it counts.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
   SongLink,
   Apple(Song),
   SoundcloudShort,
   SoundcloudPage,
   Spotify(Song),
   Tidal(Song),
}

fn kinds(service: &str) -> &'static [&'static str] {
   SERVICES
      .iter()
      .find(|(name, ..)| *name == service)
      .map_or(&[], |(_, _, kinds)| kinds)
}

fn slug(text: &str) -> bool {
   let bytes = text.as_bytes();
   bytes.len() >= 3
      && !matches!(bytes[0], b'-' | b'_')
      && !matches!(bytes[bytes.len() - 1], b'-' | b'_')
      && bytes
         .iter()
         .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// The parsers whose hosts match, in the original's order.
pub fn plans(link: &Link) -> Vec<Plan> {
   let path: Vec<&str> = link.path.iter().map(String::as_str).collect();
   let at = |index: usize| path.get(index).copied();
   let mut plans = Vec::new();
   let host = link.host.as_str();
   if matches!(
      host,
      "song.link"
         | "album.link"
         | "artist.link"
         | "pods.link"
         | "playlist.link"
         | "mylink.page"
         | "odesli.co"
   ) {
      let ok = match (at(0), at(1), at(2)) {
         (Some(_), _, Some(_)) | (None, ..) => false,
         (Some(_), Some(second), None) => slug(second),
         (Some(first), None, None) => slug(first),
      };
      if ok {
         plans.push(Plan::SongLink);
      }
   }
   if matches!(host, "music.apple.com" | "geo.music.apple.com")
      && let (Some(_), Some(kind), Some(_), Some(id), None) = (at(0), at(1), at(2), at(3), at(4))
      && kinds("applemusic").contains(&kind)
   {
      plans.push(Plan::Apple(Song::new("applemusic", kind, id)));
   }
   if host == "on.soundcloud.com" {
      if at(0).is_some() && at(1).is_none() {
         plans.push(Plan::SoundcloudShort);
      }
   } else if matches!(host, "soundcloud.com" | "m.soundcloud.com") {
      let valid = match (at(0), at(1), at(2), at(3)) {
         (Some(_), None, ..) => true,
         (Some(_), Some(second), None, _) => second != "sets",
         (Some(_), Some("sets"), Some(_), None) => true,
         _ => false,
      };
      if valid {
         plans.push(Plan::SoundcloudPage);
      }
   }
   if host == "open.spotify.com"
      && let (Some(kind), Some(id), None) = (at(0), at(1), at(2))
      && kinds("spotify").contains(&kind)
   {
      plans.push(Plan::Spotify(Song::new("spotify", kind, id)));
   }
   if matches!(host, "tidal.com" | "www.tidal.com" | "listen.tidal.com") {
      let (kind, id) = match (at(0), at(1), at(2), at(3)) {
         (_, _, Some(kind), Some(id)) => (Some(kind), Some(id)),
         (kind, id, ..) => (kind, id),
      };
      if let (Some(kind), Some(id)) = (kind, id)
         && kinds("tidal").contains(&kind)
      {
         let ok = if kind == "playlist" {
            id.bytes()
               .all(|byte| byte == b'-' || byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
         } else {
            id.parse::<f64>().is_ok()
         };
         if ok {
            plans.push(Plan::Tidal(Song::new("tidal", kind, id)));
         }
      }
   }
   plans
}

/// The JSON in a Next.js page's `__NEXT_DATA__` script.
pub fn next_data(html: &str) -> Option<&str> {
   const START: &str = "id=\"__NEXT_DATA__\" type=\"application/json\">";
   let start = html.find(START)? + START.len();
   let end = html[start..].find("</script>")?;
   Some(&html[start..start + end])
}

/// The `/assets/index~hash.js` script on Apple Music's web page.
pub fn apple_asset(html: &str) -> Option<&str> {
   const START: &str = "src=\"/assets/index~";
   let mut from = 0;
   while let Some(found) = html[from..].find(START) {
      let at = from + found;
      let tail = &html[at + START.len()..];
      let word = tail
         .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
         .unwrap_or(tail.len());
      if word > 0 && tail[word..].starts_with(".js\"") {
         return Some(&html[at + 5..at + START.len() + word + 3]);
      }
      from = at + START.len();
   }
   None
}

/// The first `name="ey..."` string in Apple's script, the web player's token.
pub fn apple_token(script: &str) -> Option<&str> {
   let mut from = 0;
   while let Some(found) = script[from..].find("=\"ey") {
      let at = from + found;
      let word_before = script[..at]
         .chars()
         .next_back()
         .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
      let start = at + 2;
      if word_before && let Some(end) = script[start..].find('"') {
         return Some(&script[start..start + end]);
      }
      from = at + 2;
   }
   None
}

/// The page that checks an Apple Music song exists, as the original's
/// `applemusicLink`.
pub fn apple_link(kind: &str, id: &str) -> String {
   format!("https://music.apple.com/us/{kind}/songspotlight/{id}")
}

/// A song's page for "Copy link" before its details have loaded. SoundCloud
/// ids have no page of their own.
pub fn song_link(song: &Song) -> Option<String> {
   match song.service.as_str() {
      "spotify" => {
         Some(format!(
            "https://open.spotify.com/{}/{}",
            song.kind, song.id
         ))
      },
      "applemusic" => Some(apple_link(&song.kind, &song.id)),
      "tidal" => Some(format!("https://tidal.com/{}/{}", song.kind, song.id)),
      _ => None,
   }
}

pub fn encode(text: &str) -> String {
   use std::fmt::Write;
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'*') {
         out.push(char::from(byte));
      } else {
         let _ = write!(out, "%{byte:02X}");
      }
   }
   out
}

/// `url` with `pairs` added to its query, as `URLSearchParams.set`.
pub fn with_query(url: &str, pairs: &[(&str, &str)]) -> String {
   let query: Vec<String> = pairs
      .iter()
      .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
      .collect();
   let joiner = if url.contains('?') { '&' } else { '?' };
   format!("{url}{joiner}{}", query.join("&"))
}

pub fn percent_decode(text: &str) -> String {
   let bytes = text.as_bytes();
   let mut out = Vec::with_capacity(bytes.len());
   let mut index = 0;
   while index < bytes.len() {
      if bytes[index] == b'%'
         && index + 2 < bytes.len()
         && let Some(hex) = text.get(index + 1..index + 3)
         && let Ok(byte) = u8::from_str_radix(hex, 16)
      {
         out.push(byte);
         index += 3;
         continue;
      }
      out.push(bytes[index]);
      index += 1;
   }
   String::from_utf8_lossy(&out).into_owned()
}

/// The kind and id in SoundCloud's oEmbed player, like `("track", "123")`.
pub fn soundcloud_embed(html: &str) -> Option<(String, String)> {
   let player = html.find("w.soundcloud.com")?;
   let rest = &html[player..];
   let start = rest.find("url=")? + 4;
   let rest = &rest[start..];
   let end = rest.find(['&', '"']).unwrap_or(rest.len());
   let decoded = percent_decode(&rest[..end]);
   let splits: Vec<&str> = decoded.split('/').filter(|part| !part.is_empty()).collect();
   let (kind, id) = (splits.get(2)?, splits.get(3)?);
   let mut kind = (*kind).to_owned();
   kind.pop();
   Some((kind, (*id).to_owned()))
}

/// A page's `<link rel="canonical">`, where a short link lands.
pub fn canonical(html: &str) -> Option<&str> {
   let at = html.find("rel=\"canonical\"")?;
   let tag_start = html[..at].rfind('<')?;
   let tag_end = at + html[at..].find('>')?;
   let tag = &html[tag_start..tag_end];
   let start = tag.find("href=\"")? + 6;
   let end = tag[start..].find('"')?;
   Some(&tag[start..start + end])
}

pub fn spotify_link(uri: &str) -> Option<String> {
   let mut parts = uri.split(':');
   match (parts.next(), parts.next(), parts.next()) {
      (Some("spotify"), Some(kind), Some(id)) if !kind.is_empty() && !id.is_empty() => {
         Some(format!("https://open.spotify.com/{kind}/{id}"))
      },
      _ => None,
   }
}

/// Spotify's CDN picture moved to `i.scdn.co`, which Discord's image proxy
/// loads.
pub fn spotify_picture(url: &str) -> String {
   if let Some(scheme) = url.find("://")
      && let Some(image) = url.find(".spotifycdn.com/image")
      && image > scheme
   {
      return format!(
         "{}://i.scdn.co/image{}",
         &url[..scheme],
         &url[image + ".spotifycdn.com/image".len()..]
      );
   }
   url.to_owned()
}

pub fn apple_artwork(url: &str) -> String {
   url.replace("{w}", "128").replace("{h}", "128")
}

pub fn tidal_picture(key: &str) -> String {
   format!(
      "https://resources.tidal.com/images/{}/160x160.jpg",
      key.replace('-', "/")
   )
}

/// Tidal links with `https`, as the original's `prettyLink`.
pub fn pretty_link(link: &str) -> String {
   match link.find("://") {
      Some(at) => format!("https{}", &link[at..]),
      None => link.to_owned(),
   }
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
   let mut out = Vec::with_capacity(text.len() * 3 / 4);
   let mut buffer = 0_u32;
   let mut bits = 0;
   for byte in text.bytes() {
      let value = match byte {
         b'A'..=b'Z' => byte - b'A',
         b'a'..=b'z' => byte - b'a' + 26,
         b'0'..=b'9' => byte - b'0' + 52,
         b'+' | b'-' => 62,
         b'/' | b'_' => 63,
         b'=' | b'\n' | b'\r' => continue,
         _ => return None,
      };
      buffer = (buffer << 6) | u32::from(value);
      bits += 6;
      if bits >= 8 {
         bits -= 8;
         out.push((buffer >> bits) as u8);
      }
   }
   Some(out)
}

const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] = [
   "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `ms` as an HTTP date, which the API compares in `If-Modified-Since`.
pub fn http_date(ms: u64) -> String {
   let seconds = ms / 1000;
   let days = seconds / 86_400;
   let clock = seconds % 86_400;
   // Days to a civil date, from Howard Hinnant's `civil_from_days`.
   let z = days as i64 + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!(
      "{}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
      DAYS[(days % 7) as usize],
      MONTHS[(month - 1) as usize],
      clock / 3600,
      clock % 3600 / 60,
      clock % 60
   )
}

/// The date words of an HTTP date, for "Last updated".
pub fn date_part(at: &str) -> Option<String> {
   let words: Vec<&str> = at.split_whitespace().collect();
   (words.len() >= 4).then(|| words[1..4].join(" "))
}

pub fn format_duration_ms(ms: u64) -> String {
   let seconds = ms / 1000;
   format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The cover's hover line: "Jane Remover's Top tracks" or "Star people by
/// Jane Remover".
pub fn cover_line(kind: &str, label: &str, sublabel: &str) -> String {
   if matches!(kind, "user" | "artist") {
      format!("{label}'s {sublabel}")
   } else {
      format!("{label} by {sublabel}")
   }
}

/// Adds a song to your list, with the original's refusals.
pub fn add(list: &mut Vec<Song>, song: Song) -> Result<(), &'static str> {
   if list.len() >= SONG_LIMIT {
      return Err("Not enough space");
   }
   if list.iter().any(|have| have.sid() == song.sid()) {
      return Err("You've already added this song");
   }
   list.push(song);
   Ok(())
}

/// Moves the song at `index` one place up or down, false at either end.
pub fn shift(list: &mut [Song], index: usize, up: bool) -> bool {
   let other = if up {
      index.checked_sub(1)
   } else {
      Some(index + 1).filter(|&other| other < list.len())
   };
   match other {
      Some(other) if index < list.len() => {
         list.swap(index, other);
         true
      },
      _ => false,
   }
}

/// How many songs a profile shows before "Show more", from the setting.
pub fn shown(total: usize, limit: f64, expanded: bool) -> usize {
   if expanded {
      return total;
   }
   let limit = if limit.is_finite() {
      limit.round().clamp(1.0, SONG_LIMIT as f64) as usize
   } else {
      SONG_LIMIT
   };
   total.min(limit)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn cleans_links() {
      let link = clean("http://user:pw@Open.Spotify.com:443/track/abc/?si=1#x").unwrap();
      assert_eq!(link.cleaned, "https://open.spotify.com/track/abc");
      assert_eq!(link.host, "open.spotify.com");
      assert_eq!(link.path, ["track", "abc"]);
      assert!(clean("spotify:track:abc").is_none());
   }

   #[test]
   fn plans_each_service() {
      let plan = |text: &str| plans(&clean(text).unwrap());
      assert_eq!(
         plan("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"),
         [Plan::Spotify(Song::new(
            "spotify",
            "track",
            "4uLU6hMCjMI75M1A2tKUQC"
         ))]
      );
      assert!(plan("https://open.spotify.com/show/abc").is_empty());
      assert_eq!(plan("https://music.apple.com/us/album/name/1440857781"), [
         Plan::Apple(Song::new("applemusic", "album", "1440857781"))
      ]);
      assert_eq!(plan("https://listen.tidal.com/album/1/track/12345"), [
         Plan::Tidal(Song::new("tidal", "track", "12345"))
      ]);
      assert!(plan("https://tidal.com/track/abc").is_empty());
      assert_eq!(plan("https://tidal.com/playlist/ab-12"), [Plan::Tidal(
         Song::new("tidal", "playlist", "ab-12")
      )]);
      assert_eq!(plan("https://soundcloud.com/user/sets/mix"), [
         Plan::SoundcloudPage
      ]);
      assert!(plan("https://soundcloud.com/user/sets").is_empty());
      assert_eq!(plan("https://on.soundcloud.com/abc"), [
         Plan::SoundcloudShort
      ]);
      assert_eq!(plan("https://song.link/s/abc123"), [Plan::SongLink]);
      assert!(plan("https://song.link/-ab").is_empty());
   }

   #[test]
   fn scrapes_pages() {
      let html = r#"<script id="__NEXT_DATA__" type="application/json">{"a":1}</script>"#;
      assert_eq!(next_data(html), Some(r#"{"a":1}"#));
      let page = r#"<script src="/assets/index~a1B2.js" type="module">"#;
      assert_eq!(apple_asset(page), Some("/assets/index~a1B2.js"));
      assert_eq!(
         apple_token(r#"x="no",tok="eyJhbGc.x.y",z"#),
         Some("eyJhbGc.x.y")
      );
      let embed = concat!(
         r#"<iframe src="https://w.soundcloud.com/player/?visual=true&url=https%3A%2F%2F"#,
         r#"api.soundcloud.com%2Ftracks%2F914653456&show_artwork=true"></iframe>"#
      );
      assert_eq!(
         soundcloud_embed(embed),
         Some(("track".to_owned(), "914653456".to_owned()))
      );
      let page = r#"<link rel="canonical" href="https://soundcloud.com/a/b">"#;
      assert_eq!(canonical(page), Some("https://soundcloud.com/a/b"));
   }

   #[test]
   fn builds_links_and_pictures() {
      assert_eq!(
         spotify_link("spotify:album:xyz").as_deref(),
         Some("https://open.spotify.com/album/xyz")
      );
      assert_eq!(spotify_link("album:xyz"), None);
      assert_eq!(
         spotify_picture("https://image-cdn-ak.spotifycdn.com/image/ab67"),
         "https://i.scdn.co/image/ab67"
      );
      assert_eq!(apple_artwork("a/{w}x{h}bb.jpg"), "a/128x128bb.jpg");
      assert_eq!(
         tidal_picture("a-b-c"),
         "https://resources.tidal.com/images/a/b/c/160x160.jpg"
      );
      assert_eq!(pretty_link("http://tidal.com/x"), "https://tidal.com/x");
      assert_eq!(
         with_query("https://a.b/c", &[("url", "https://x.y/z w"), ("n", "1")]),
         "https://a.b/c?url=https%3A%2F%2Fx.y%2Fz%20w&n=1"
      );
      assert_eq!(
         with_query("https://a.b/c?d=1", &[("e", "2")]),
         "https://a.b/c?d=1&e=2"
      );
      assert_eq!(
         song_link(&Song::new("applemusic", "song", "9")).as_deref(),
         Some("https://music.apple.com/us/song/songspotlight/9")
      );
      assert_eq!(song_link(&Song::new("soundcloud", "user", "9")), None);
      assert_eq!(
         base64_decode("eyJ1cmxzIjpbXX0=").unwrap(),
         br#"{"urls":[]}"#
      );
   }

   #[test]
   fn formats_lines() {
      assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
      assert_eq!(
         http_date(1_796_990_400_000),
         "Fri, 11 Dec 2026 12:00:00 GMT"
      );
      assert_eq!(
         date_part("Fri, 11 Dec 2026 12:00:00 GMT").as_deref(),
         Some("11 Dec 2026")
      );
      assert_eq!(format_duration_ms(61_500), "1:01");
      assert_eq!(
         cover_line("artist", "leroy", "Top tracks"),
         "leroy's Top tracks"
      );
      assert_eq!(
         cover_line("track", "Star people", "Jane"),
         "Star people by Jane"
      );
      assert_eq!(service_label("applemusic"), "Apple Music");
      assert!(is_list_layout("album", None));
      assert!(!is_list_layout("song", Some(false)));
   }

   #[test]
   fn keeps_list_rules() {
      let mut list = Vec::new();
      for id in 0..SONG_LIMIT {
         add(&mut list, Song::new("spotify", "track", &id.to_string())).unwrap();
      }
      assert_eq!(
         add(&mut list, Song::new("spotify", "track", "x")),
         Err("Not enough space")
      );
      list.pop();
      assert_eq!(
         add(&mut list, Song::new("spotify", "track", "0")),
         Err("You've already added this song")
      );
      assert!(shift(&mut list, 1, true));
      assert_eq!(list[0].id, "1");
      assert!(!shift(&mut list, 0, true));
      assert!(!shift(&mut list, 4, false));
      assert!(Song::new("tidal", "track", "1").supported());
      assert!(!Song::new("tidal", "song", "1").supported());
   }

   #[test]
   fn clamps_shown_songs() {
      assert_eq!(shown(6, 2.0, false), 2);
      assert_eq!(shown(6, 2.0, true), 6);
      assert_eq!(shown(1, 9.0, false), 1);
      assert_eq!(shown(6, f64::NAN, false), 6);
      assert_eq!(shown(6, 0.0, false), 1);
   }
}
