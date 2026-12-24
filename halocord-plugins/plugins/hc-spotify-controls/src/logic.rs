//! Player rules kept free of host calls so they can be tested.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
   #[default]
   Off,
   Context,
   Track,
}

impl Repeat {
   pub fn parse(text: &str) -> Self {
      match text {
         "context" => Self::Context,
         "track" => Self::Track,
         _ => Self::Off,
      }
   }

   /// What a press on the repeat button moves to, in Spotify's own order.
   pub const fn next(self) -> Self {
      match self {
         Self::Off => Self::Context,
         Self::Context => Self::Track,
         Self::Track => Self::Off,
      }
   }

   pub const fn name(self) -> &'static str {
      match self {
         Self::Off => "off",
         Self::Context => "context",
         Self::Track => "track",
      }
   }
}

/// The link for a Spotify path like `/track/<id>`: a `spotify:` URI for the
/// app, else the web player's address.
pub fn external(path: &str, uris: bool) -> String {
   if uris {
      let mut out = String::from("spotify:");
      for (index, part) in path.split('/').enumerate() {
         if index > 1 {
            out.push(':');
         }
         out.push_str(part);
      }
      out
   } else {
      format!("https://open.spotify.com{path}")
   }
}

/// `m:ss`, with hours in front once there are any.
pub fn duration(ms: u64) -> String {
   let seconds = ms / 1000;
   let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
   if hours > 0 {
      format!("{hours}:{minutes:02}:{seconds:02}")
   } else {
      format!("{minutes}:{seconds:02}")
   }
}

/// Where the song is now: the last known spot, moved on by the time since while
/// it plays.
pub fn position(known: u64, known_at: u64, now: u64, playing: bool, length: u64) -> u64 {
   let moved = if playing {
      known + now.saturating_sub(known_at)
   } else {
      known
   };
   if length > 0 { moved.min(length) } else { moved }
}

/// Previous goes back to the start of the song once more than three seconds
/// have played.
pub fn restarts(position: u64, setting: bool) -> bool {
   setting && position > 3000
}

/// The panel's lines under the title: "by" the artists, then "on" the album.
pub fn subtitle(artists: &[String], album: &str) -> String {
   let mut lines = Vec::new();
   let named: Vec<&str> = artists
      .iter()
      .map(String::as_str)
      .filter(|name| !name.is_empty())
      .collect();
   if !named.is_empty() {
      lines.push(format!("by {}", named.join(", ")));
   }
   if !album.is_empty() {
      lines.push(format!("on {album}"));
   }
   lines.join("\n")
}

/// A fingerprint of the Spotify activity Discord shows for you, which changes
/// on every play, pause, skip and seek.
pub fn fingerprint(sync_id: Option<&str>, start: Option<u64>, end: Option<u64>) -> String {
   match sync_id {
      Some(id) => format!("{id}:{}:{}", start.unwrap_or(0), end.unwrap_or(0)),
      None => String::new(),
   }
}

#[expect(clippy::cast_precision_loss, reason = "a bar's share")]
pub fn progress(position: u64, length: u64) -> f32 {
   if length == 0 {
      0.0
   } else {
      (position as f32 / length as f32).clamp(0.0, 1.0)
   }
}

/// Where the volume slider was dragged to.
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped"
)]
pub fn volume(value: &str) -> Option<u32> {
   let level: f32 = value.trim().parse().ok()?;
   level.is_finite().then(|| level.round().clamp(0.0, 100.0) as u32)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_volume_slider() {
      assert_eq!(volume("49.6"), Some(50));
      assert_eq!(volume("140"), Some(100));
      assert_eq!(volume("NaN"), None);
      assert_eq!(volume("loud"), None);
   }

   #[test]
   fn repeat_cycles() {
      assert_eq!(Repeat::parse("off").next(), Repeat::Context);
      assert_eq!(Repeat::Context.next(), Repeat::Track);
      assert_eq!(Repeat::Track.next(), Repeat::Off);
      assert_eq!(Repeat::parse("weird"), Repeat::Off);
      assert_eq!(Repeat::Track.name(), "track");
   }

   #[test]
   fn links() {
      assert_eq!(external("/track/abc", true), "spotify:track:abc");
      assert_eq!(
         external("/album/x", false),
         "https://open.spotify.com/album/x"
      );
   }

   #[test]
   fn times() {
      assert_eq!(duration(0), "0:00");
      assert_eq!(duration(65_400), "1:05");
      assert_eq!(duration(3_725_000), "1:02:05");
      assert_eq!(position(1000, 10, 2010, true, 0), 3000);
      assert_eq!(position(1000, 10, 2010, false, 0), 1000);
      assert_eq!(position(1000, 10, 99_999, true, 5000), 5000);
      assert!(restarts(3001, true));
      assert!(!restarts(3000, true));
      assert!(!restarts(9000, false));
      assert!((progress(50, 100) - 0.5).abs() < f32::EPSILON);
      assert!(progress(5, 0).abs() < f32::EPSILON);
   }

   #[test]
   fn text() {
      let artists = ["A".to_owned(), String::new(), "B".to_owned()];
      assert_eq!(subtitle(&artists, "Album"), "by A, B\non Album");
      assert_eq!(subtitle(&[], "Album"), "on Album");
      assert_eq!(subtitle(&[], ""), "");
      assert_eq!(fingerprint(Some("s"), Some(1), None), "s:1:0");
      assert_eq!(fingerprint(None, Some(1), Some(2)), "");
   }
}
