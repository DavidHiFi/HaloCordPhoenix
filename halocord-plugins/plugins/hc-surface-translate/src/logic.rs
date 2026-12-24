//! Pure pieces of Surface Translate: the keyless Google Translate address
//! the original used, language-code tidying, and how a translated name is
//! written when the original stays beside it.

/// Where a text was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
   Name,
   Topic,
   Message,
}

/// `text` made safe for a URL query value.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// A language code from the settings, or `fallback` when it is empty or odd.
#[must_use]
pub fn language(code: &str, fallback: &str) -> String {
   let code = code.trim();
   if code.is_empty() || code.len() > 10 || !code.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
      fallback.to_owned()
   } else {
      code.to_owned()
   }
}

/// The part before any `-` or `_`, lowercased: "en-US" is "en".
#[must_use]
pub fn base(code: &str) -> String {
   code.trim().to_ascii_lowercase().split(['-', '_']).next().unwrap_or("").to_owned()
}

/// The keyless Google Translate address for one request, detecting the
/// source language on its own.
#[must_use]
pub fn google_url(to: &str, text: &str) -> String {
   format!(
      "https://translate.googleapis.com/translate_a/single?client=gtx&dj=1&dt=t&sl=auto&tl={}&q={}",
      encode(&language(to, "en")),
      encode(text)
   )
}

/// The name to show: the translation, with the original in brackets when
/// `show_original` is on.
#[must_use]
pub fn shown(translated: &str, original: &str, show_original: bool) -> String {
   if show_original {
      format!("{translated} ({original})")
   } else {
      translated.to_owned()
   }
}

/// The topic to show: the translation, with the original on its own lines below when
/// `show_original` is on.
#[must_use]
pub fn shown_topic(translated: &str, original: &str, show_original: bool) -> String {
   if show_original {
      format!("{translated}\n\nOriginal: {original}")
   } else {
      translated.to_owned()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn urls_encode() {
      let url = google_url("en", "announcements");
      assert!(url.starts_with("https://translate.googleapis.com/translate_a/single?"), "{url}");
      assert!(url.contains("tl=en"), "{url}");
      assert!(url.contains("q=announcements"), "{url}");
      assert!(google_url("  ", "x y").contains("tl=en"));
      assert!(google_url("de", "a&b").contains("q=a%26b"));
   }

   #[test]
   fn languages_tidy() {
      assert_eq!(base("en-US"), "en");
      assert_eq!(base("PT_br"), "pt");
      assert_eq!(language("es", "en"), "es");
      assert_eq!(language("en<script>", "en"), "en");
      assert_eq!(language("", "en"), "en");
   }

   #[test]
   fn names_show_original_when_asked() {
      assert_eq!(shown("announcements", "ankundigungen", false), "announcements");
      assert_eq!(shown("announcements", "ankundigungen", true), "announcements (ankundigungen)");
      assert_eq!(shown_topic("rules", "regeln", false), "rules");
      assert_eq!(shown_topic("rules", "regeln", true), "rules\n\nOriginal: regeln");
   }
}
