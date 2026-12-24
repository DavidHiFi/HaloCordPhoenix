//! Which attachments count as voice messages or audio, with no Sunbird
//! calls, so it tests on the host.

/// Whether an attachment of `kind` named `name` is audio.
#[must_use]
pub fn is_audio(name: Option<&str>, kind: Option<&str>) -> bool {
   if kind.is_some_and(|kind| kind.to_ascii_lowercase().starts_with("audio/")) {
      return true;
   }
   name.and_then(|name| name.rsplit_once('.')).is_some_and(|(_, ext)| {
      ["ogg", "opus", "mp3", "m4a", "wav", "flac", "aac", "weba"]
         .iter()
         .any(|known| known.eq_ignore_ascii_case(ext))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn audio() {
      assert!(is_audio(Some("voice-message.ogg"), Some("audio/ogg")));
      assert!(is_audio(Some("song.FLAC"), None));
      assert!(is_audio(None, Some("audio/mpeg")));
      assert!(!is_audio(Some("clip.mp4"), Some("video/mp4")));
      assert!(!is_audio(None, None));
   }
}
