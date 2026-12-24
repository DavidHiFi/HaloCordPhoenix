//! The status text for a listening activity, kept apart so it can be tested on the host.

/// Discord's activity type for "Listening to".
pub const LISTENING: u64 = 2;

/// Discord cuts an activity name at 128 characters.
pub const MAX_NAME: usize = 128;

/// What one listening activity holds.
#[derive(Default)]
pub struct Song<'a> {
   /// The app, such as "Spotify".
   pub app:    &'a str,
   /// The song, from `details`.
   pub song:   &'a str,
   /// The artists, from `state`.
   pub artist: &'a str,
   /// The album, from `assets.large_text`.
   pub album:  &'a str,
}

/// Whether an activity should be renamed: a listening activity, from Spotify when `only_spotify`.
#[must_use]
pub fn wanted(kind: u64, app: &str, only_spotify: bool) -> bool {
   kind == LISTENING && (!only_spotify || app.eq_ignore_ascii_case("spotify"))
}

/// Fills `{song}`, `{artist}`, `{album}` and `{app}` in `format`. Gives nothing when there is no
/// song or the result is blank, so the activity keeps its own name.
#[must_use]
pub fn label(format: &str, song: &Song<'_>) -> Option<String> {
   let title = song.song.trim();
   if title.is_empty() {
      return None;
   }
   let format = if format.trim().is_empty() { "{song}" } else { format };
   let filled = format
      .replace("{song}", title)
      .replace("{artist}", song.artist.trim())
      .replace("{album}", song.album.trim())
      .replace("{app}", song.app.trim());
   let tidy = tidy(&filled);
   if tidy.is_empty() {
      return None;
   }
   Some(tidy.chars().take(MAX_NAME).collect())
}

/// Drops separators left dangling by an empty field, such as "Song - " when the artist is unknown.
fn tidy(text: &str) -> String {
   let mut out = text.trim().to_owned();
   loop {
      let before = out.len();
      for sep in [" - ", " – ", " — ", " by", " ·", " |", ",", " -", "()", "[]"] {
         if let Some(rest) = out.strip_suffix(sep) {
            out = rest.trim_end().to_owned();
         }
      }
      out = out.trim().to_owned();
      if out.len() == before {
         return out;
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn song() -> Song<'static> {
      Song { app: "Spotify", song: "Blinding Lights", artist: "The Weeknd", album: "After Hours" }
   }

   #[test]
   fn plain_song() {
      assert_eq!(label("{song}", &song()).as_deref(), Some("Blinding Lights"));
   }

   #[test]
   fn song_and_artist() {
      assert_eq!(label("{song} - {artist}", &song()).as_deref(), Some("Blinding Lights - The Weeknd"));
   }

   #[test]
   fn missing_artist_drops_dangling_separator() {
      let song = Song { artist: "", ..song() };
      assert_eq!(label("{song} - {artist}", &song).as_deref(), Some("Blinding Lights"));
      assert_eq!(label("{song} by {artist}", &song).as_deref(), Some("Blinding Lights"));
   }

   #[test]
   fn no_song_keeps_name() {
      let song = Song { song: "  ", ..song() };
      assert_eq!(label("{song}", &song), None);
   }

   #[test]
   fn blank_format_means_song() {
      assert_eq!(label("  ", &song()).as_deref(), Some("Blinding Lights"));
   }

   #[test]
   fn long_name_is_cut() {
      let long = "x".repeat(300);
      let song = Song { song: &long, ..song() };
      assert_eq!(label("{song}", &song).map(|name| name.chars().count()), Some(MAX_NAME));
   }

   #[test]
   fn only_listening() {
      assert!(wanted(2, "Spotify", true));
      assert!(wanted(2, "Apple Music", false));
      assert!(!wanted(2, "Apple Music", true));
      assert!(!wanted(0, "Spotify", false));
   }

   #[test]
   fn album_and_app() {
      assert_eq!(label("{song} ({album}) on {app}", &song()).as_deref(), Some("Blinding Lights (After Hours) on Spotify"));
   }
}
