//! Which attachments are text and how their bytes become clipboard text, with
//! no Sunbird calls, so it tests on the host.

/// Whether a file named `name` with `kind` (its MIME type) reads as text,
/// going by `extensions`, a comma or space separated list like `txt, md, rs`.
#[must_use]
pub fn is_text(name: Option<&str>, kind: Option<&str>, extensions: &str) -> bool {
   if kind.is_some_and(|kind| {
      let kind = kind.to_ascii_lowercase();
      kind.starts_with("text/")
         || kind.starts_with("application/json")
         || kind.starts_with("application/xml")
         || kind.starts_with("application/x-sh")
         || kind.starts_with("application/javascript")
   }) {
      return true;
   }
   let Some(extension) = name.and_then(|name| name.rsplit_once('.')).map(|(_, ext)| ext) else {
      return false;
   };
   extensions
      .split([',', ' ', ';'])
      .map(|item| item.trim().trim_start_matches('.'))
      .any(|item| !item.is_empty() && item.eq_ignore_ascii_case(extension))
}

/// The text of `bytes`, cut at `limit` bytes on a character edge, and
/// whether it was cut. Bytes that are not UTF-8 become U+FFFD.
#[must_use]
pub fn text(bytes: &[u8], limit: usize) -> (String, bool) {
   let cut = bytes.len() > limit;
   let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]).into_owned();
   // A character split by the cut decodes as one replacement at the end.
   if cut && text.ends_with('\u{FFFD}') {
      text.pop();
   }
   let text = text.strip_prefix('\u{FEFF}').map(str::to_owned).unwrap_or(text);
   (text, cut)
}

#[cfg(test)]
mod tests {
   use super::*;

   const LIST: &str = "txt, md,.rs log";

   #[test]
   fn text_files() {
      assert!(is_text(Some("notes.TXT"), None, LIST));
      assert!(is_text(Some("main.rs"), None, LIST));
      assert!(is_text(Some("server.log"), None, LIST));
      assert!(is_text(Some("data.bin"), Some("text/plain; charset=utf-8"), LIST));
      assert!(is_text(Some("x"), Some("application/json"), LIST));
      assert!(!is_text(Some("photo.png"), Some("image/png"), LIST));
      assert!(!is_text(Some("README"), None, LIST));
      assert!(!is_text(None, None, LIST));
      assert!(!is_text(Some("a.txt"), None, ""));
   }

   #[test]
   fn cutting() {
      assert_eq!(text(b"hello", 10), ("hello".to_owned(), false));
      assert_eq!(text(b"hello", 3), ("hel".to_owned(), true));
      // "é" is two bytes; a cut through it drops the half.
      assert_eq!(text("aé".as_bytes(), 2), ("a".to_owned(), true));
      assert_eq!(text("\u{FEFF}hi".as_bytes(), 10), ("hi".to_owned(), false));
   }
}
