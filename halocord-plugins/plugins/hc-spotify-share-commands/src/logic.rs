//! The parts of SpotifyShareCommands that need no host: which link each command
//! shares.

/// The commands, in the order the original lists them.
pub const NAMES: [&str; 3] = ["track", "album", "artist"];

/// What Spotify says is playing, cut to what the links need.
#[derive(Default, Debug)]
pub struct Track {
   /// None for a local file, which Spotify cannot link.
   pub id:         Option<String>,
   pub album:      Option<String>,
   pub artist_url: Option<String>,
}

pub const NOT_PLAYING: &str = "You're not listening to any music.";
pub const NOT_ON_SPOTIFY: &str = "Failed to find the track on spotify.";

pub fn description(name: &str) -> String {
   format!("Share your current Spotify {name} in chat")
}

/// The link command `name` shares for `track`, or the reply the original gives
/// instead.
pub fn link(name: &str, track: Option<&Track>) -> Result<String, &'static str> {
   let track = track.ok_or(NOT_PLAYING)?;
   let id = track.id.as_deref().ok_or(NOT_ON_SPOTIFY)?;
   let found = match name {
      "track" => Some(format!("https://open.spotify.com/track/{id}")),
      "album" => {
         let album = track.album.as_ref();
         album.map(|album| format!("https://open.spotify.com/album/{album}"))
      },
      _ => track.artist_url.clone(),
   };
   found.ok_or(NOT_ON_SPOTIFY)
}

/// The message sent: the typed words, if any, before the link.
pub fn compose(message: Option<&str>, link: &str) -> String {
   match message.map(str::trim).filter(|text| !text.is_empty()) {
      Some(text) => format!("{text} {link}"),
      None => link.to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn playing() -> Track {
      Track {
         id:         Some("4uLU6hMCjMI75M1A2tKUQC".to_owned()),
         album:      Some("6N9PS4QXF1D0OWPk0Sxtb4".to_owned()),
         artist_url: Some("https://open.spotify.com/artist/0gxyHStUsqpMadRV0Di1Qt".to_owned()),
      }
   }

   #[test]
   fn links_each_kind() {
      let track = playing();
      assert_eq!(
         link("track", Some(&track)).as_deref(),
         Ok("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC")
      );
      assert_eq!(
         link("album", Some(&track)).as_deref(),
         Ok("https://open.spotify.com/album/6N9PS4QXF1D0OWPk0Sxtb4")
      );
      assert_eq!(
         link("artist", Some(&track)).as_deref(),
         Ok("https://open.spotify.com/artist/0gxyHStUsqpMadRV0Di1Qt")
      );
   }

   #[test]
   fn answers_like_the_original() {
      assert_eq!(link("track", None), Err(NOT_PLAYING));
      let local = Track {
         id: None,
         ..playing()
      };
      assert_eq!(link("album", Some(&local)), Err(NOT_ON_SPOTIFY));
      assert_eq!(
         description("album"),
         "Share your current Spotify album in chat"
      );
   }

   #[test]
   fn puts_words_first() {
      assert_eq!(compose(Some("listen"), "https://x"), "listen https://x");
      assert_eq!(compose(Some("  "), "https://x"), "https://x");
      assert_eq!(compose(None, "https://x"), "https://x");
   }
}
