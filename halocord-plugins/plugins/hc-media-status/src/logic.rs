//! What the activity says. Kept free of the SDK so it tests on the host.

use std::fmt::Write as _;

/// How episode numbers are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpisodeFormat {
   Natural,
   Short,
   Minimal,
}

/// One playing thing from the media server, as the original plugin shaped it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Media {
   pub title:         String,
   pub is_audio:      bool,
   pub is_episode:    bool,
   pub is_photo:      bool,
   pub is_paused:     bool,
   pub series:        String,
   pub season:        Option<u64>,
   pub episode:       Option<u64>,
   pub year:          Option<u64>,
   pub artist:        String,
   pub album_title:   String,
   pub photographer:  String,
   pub duration_ms:   Option<u64>,
   pub position_ms:   Option<u64>,
   /// A link to the cover without any key, or empty.
   pub cover:         String,
}

/// The small server picture beside the cover.
#[derive(Clone, Copy, Debug)]
pub struct Badge<'a> {
   pub server: &'a str,
   pub name:   &'a str,
}

/// How the activity is written.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
   pub format:        EpisodeFormat,
   pub prefer_series: bool,
   pub show_times:    bool,
   /// Set when the cover may show.
   pub badge:         Option<Badge<'a>>,
}

/// The link to an item's cover. Jellyfin gives covers out without a sign-in, so it holds no key.
#[must_use]
pub fn cover(server: &str, item: &str) -> String {
   if item.is_empty() { String::new() } else { format!("{server}/Items/{item}/Images/Primary") }
}

/// Whether an activity is something besides this plugin's own. Type 4 is the custom status.
#[must_use]
pub fn is_other(kind: Option<u64>, application: &str, own: u64) -> bool {
   kind != Some(4) && application != own.to_string()
}

/// The server's address without a trailing slash, or none when it is not a web address.
#[must_use]
pub fn server(text: &str) -> Option<String> {
   let text = text.trim().trim_end_matches('/');
   let lower = text.to_ascii_lowercase();
   let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
   (!rest.is_empty() && !rest.contains(char::is_whitespace)).then(|| text.to_owned())
}

/// Seconds between checks, kept between 5 and 60, as milliseconds.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
pub const fn poll_ms(seconds: f64) -> u64 {
   let seconds = if seconds.is_nan() { 10.0 } else { seconds };
   let seconds = if seconds < 5.0 { 5.0 } else if seconds > 60.0 { 60.0 } else { seconds };
   (seconds * 1000.0) as u64
}

/// Jellyfin ticks (100-nanosecond units) as milliseconds.
#[must_use]
pub const fn ticks_ms(ticks: u64) -> u64 {
   ticks / 10_000
}

fn pad(number: u64) -> String {
   format!("{number:02}")
}

/// A season and episode in the chosen style, or empty when either is missing.
#[must_use]
pub fn episode_number(format: EpisodeFormat, season: Option<u64>, episode: Option<u64>) -> String {
   let (Some(season), Some(episode)) = (season, episode) else {
      return String::new();
   };
   match format {
      EpisodeFormat::Natural => format!("Season {season} Episode {episode}"),
      EpisodeFormat::Short => format!("S{}E{}", pad(season), pad(episode)),
      EpisodeFormat::Minimal => format!("{season}x{}", pad(episode)),
   }
}

/// The activity's first line.
#[must_use]
pub fn details(media: &Media, format: EpisodeFormat) -> String {
   if media.is_episode {
      let number = episode_number(format, media.season, media.episode);
      if number.is_empty() {
         media.series.clone()
      } else if media.series.is_empty() {
         number
      } else {
         format!("{} - {number}", media.series)
      }
   } else if media.is_audio {
      if media.album_title.is_empty() {
         media.artist.clone()
      } else if media.artist.is_empty() {
         media.album_title.clone()
      } else {
         format!("{} - {}", media.artist, media.album_title)
      }
   } else if media.is_photo {
      if media.photographer.is_empty() {
         "Viewing a photo".to_owned()
      } else {
         format!("Viewing {}'s photo", media.photographer)
      }
   } else if let Some(year) = media.year {
      format!("{} ({year})", media.title)
   } else {
      media.title.clone()
   }
}

/// The activity's second line.
#[must_use]
pub fn state(media: &Media) -> String {
   if media.is_episode && !media.title.is_empty() {
      media.title.clone()
   } else if media.is_audio && !media.album_title.is_empty() {
      format!("from {}", media.album_title)
   } else {
      "Watching".to_owned()
   }
}

/// The activity's name: the series name for episodes when asked, else the title.
#[must_use]
pub fn name(media: &Media, prefer_series: bool) -> String {
   if prefer_series && media.is_episode && !media.series.is_empty() {
      media.series.clone()
   } else {
      media.title.clone()
   }
}

/// Discord's line limit.
pub const MAX_LINE: usize = 128;

/// A line cut to Discord's limit, by characters.
#[must_use]
pub fn clip(text: &str) -> String {
   text.chars().take(MAX_LINE).collect()
}

fn json_string(text: &str, out: &mut String) {
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", letter as u32);
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
}

/// The RPC `SET_ACTIVITY` object for the media. An activity is public, so nothing in it may hold the
/// server key.
#[must_use]
pub fn activity(media: &Media, look: &Look, now: u64) -> String {
   let mut out = String::from("{\"type\":");
   out.push_str(if media.is_audio { "2" } else { "3" });
   out.push_str(",\"name\":");
   json_string(&clip(&name(media, look.prefer_series)), &mut out);
   out.push_str(",\"details\":");
   json_string(&clip(&details(media, look.format)), &mut out);
   out.push_str(",\"state\":");
   json_string(&clip(&state(media)), &mut out);
   if let Some(badge) = look.badge
      && !media.cover.is_empty()
   {
      out.push_str(",\"assets\":{\"large_image\":");
      json_string(&media.cover, &mut out);
      out.push_str(",\"large_text\":");
      json_string(&clip(&media.title), &mut out);
      out.push_str(",\"small_image\":");
      json_string(&format!("{}/web/favicon.png", badge.server), &mut out);
      out.push_str(",\"small_text\":");
      json_string(&clip(badge.name), &mut out);
      out.push('}');
   }
   if look.show_times
      && let (Some(duration), Some(position)) = (media.duration_ms, media.position_ms)
      && duration > 0
   {
      let start = now.saturating_sub(position);
      out.push_str(&format!(",\"timestamps\":{{\"start\":{start},\"end\":{}}}", start + duration));
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn episode() -> Media {
      Media {
         title:    "The Pilot".to_owned(),
         is_episode: true,
         series:   "Some Show".to_owned(),
         season:   Some(1),
         episode:  Some(2),
         ..Default::default()
      }
   }

   #[test]
   fn formats_episodes() {
      assert_eq!(episode_number(EpisodeFormat::Natural, Some(1), Some(2)), "Season 1 Episode 2");
      assert_eq!(episode_number(EpisodeFormat::Short, Some(1), Some(2)), "S01E02");
      assert_eq!(episode_number(EpisodeFormat::Minimal, Some(12), Some(3)), "12x03");
      assert_eq!(episode_number(EpisodeFormat::Short, None, Some(2)), "");
   }

   #[test]
   fn builds_the_lines() {
      let media = episode();
      assert_eq!(details(&media, EpisodeFormat::Short), "Some Show - S01E02");
      assert_eq!(state(&media), "The Pilot");
      assert_eq!(name(&media, true), "Some Show");
      assert_eq!(name(&media, false), "The Pilot");
      let song = Media { title: "Song".to_owned(), is_audio: true, artist: "Band".to_owned(), album_title: "Record".to_owned(), ..Default::default() };
      assert_eq!(details(&song, EpisodeFormat::Natural), "Band - Record");
      assert_eq!(state(&song), "from Record");
   }

   #[test]
   fn activity_json_is_shaped() {
      let mut media = episode();
      media.duration_ms = Some(3_600_000);
      media.position_ms = Some(600_000);
      let mut look = Look { format: EpisodeFormat::Short, prefer_series: false, show_times: true, badge: None };
      media.cover = cover("https://h", "7");
      let json = activity(&media, &look, 10_000_000);
      assert!(!json.contains("assets"));
      assert!(json.contains("\"type\":3"));
      assert!(json.contains("\"name\":\"The Pilot\""));
      assert!(json.contains("\"timestamps\":{\"start\":9400000,\"end\":13000000}"));
      look.show_times = false;
      look.badge = Some(Badge { server: "https://h", name: "Home" });
      let silent = activity(&media, &look, 10_000_000);
      assert!(silent.contains(
         "\"assets\":{\"large_image\":\"https://h/Items/7/Images/Primary\",\"large_text\":\"The Pilot\",\
          \"small_image\":\"https://h/web/favicon.png\",\"small_text\":\"Home\"}"
      ));
      assert!(is_other(Some(0), "", 5) && is_other(Some(2), "6", 5));
      assert!(!is_other(Some(4), "", 5) && !is_other(Some(3), "5", 5));
      assert!(!silent.contains("timestamps"));
      assert_eq!(ticks_ms(10_000_000), 1000);
      assert_eq!(poll_ms(1.0), 5000);
      assert_eq!(poll_ms(999.0), 60_000);
      assert_eq!(server("http://localhost:8096/").as_deref(), Some("http://localhost:8096"));
      assert_eq!(server("localhost"), None);
   }
}
