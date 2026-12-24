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
   } else if media.is_audio {
      "Listening".to_owned()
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

/// The RPC `SET_ACTIVITY` object for the media. No cover art: the cover links
/// carry the server key, and an activity is public, so they must never be in it.
#[must_use]
pub fn activity(media: &Media, format: EpisodeFormat, prefer_series: bool, show_times: bool, now: u64) -> String {
   let mut out = String::from("{\"type\":");
   out.push_str(if media.is_audio { "2" } else { "3" });
   out.push_str(",\"name\":");
   json_string(&clip(&name(media, prefer_series)), &mut out);
   out.push_str(",\"details\":");
   json_string(&clip(&details(media, format)), &mut out);
   out.push_str(",\"state\":");
   json_string(&clip(&state(media)), &mut out);
   if show_times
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
      let json = activity(&media, EpisodeFormat::Short, false, true, 10_000_000);
      assert!(json.contains("\"type\":3"));
      assert!(json.contains("\"name\":\"The Pilot\""));
      assert!(json.contains("\"timestamps\":{\"start\":9400000,\"end\":13000000}"));
      let silent = activity(&media, EpisodeFormat::Short, false, false, 10_000_000);
      assert!(!silent.contains("timestamps"));
      assert_eq!(ticks_ms(10_000_000), 1000);
      assert_eq!(poll_ms(1.0), 5000);
      assert_eq!(poll_ms(999.0), 60_000);
      assert_eq!(server("http://localhost:8096/").as_deref(), Some("http://localhost:8096"));
      assert_eq!(server("localhost"), None);
   }
}
