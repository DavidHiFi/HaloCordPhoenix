//! The tracked list and the Google Translate address, kept free of the SDK.

/// The people in the comma-separated setting, in order, without repeats.
pub fn tracked(setting: &str) -> Vec<u64> {
   let mut out = Vec::new();
   for id in setting.split(',').filter_map(|part| part.trim().parse::<u64>().ok()) {
      if !out.contains(&id) {
         out.push(id);
      }
   }
   out
}

/// The setting with `id` added or taken out, and whether it is now in.
pub fn toggle(setting: &str, id: u64) -> (String, bool) {
   let mut ids = tracked(setting);
   let now_in = if let Some(at) = ids.iter().position(|known| *known == id) {
      ids.remove(at);
      false
   } else {
      ids.push(id);
      true
   };
   (ids.iter().map(u64::to_string).collect::<Vec<_>>().join(","), now_in)
}

pub fn url_encode(value: &str) -> String {
   let mut out = String::new();
   for byte in value.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            out.push(char::from(byte));
         },
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// Google's keyless web endpoint, the one the translate.google.com widget uses.
pub fn google_url(target: &str, text: &str) -> String {
   format!(
      "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
      url_encode(target),
      url_encode(text)
   )
}

/// `pt-BR` and `pt` are the same language for skipping.
pub fn base_language(code: &str) -> String {
   code.split(['-', '_']).next().unwrap_or(code).trim().to_ascii_lowercase()
}

/// Whether a translation is worth showing.
pub fn worth_showing(
   original: &str,
   translated: &str,
   from: &str,
   skip: &str,
   target: &str,
) -> bool {
   let from = base_language(from);
   !translated.trim().is_empty()
      && translated.trim() != original.trim()
      && from != base_language(skip)
      && from != base_language(target)
}

pub fn target_or_default(setting: &str) -> String {
   let code = setting.trim();
   if code.is_empty() { "en".to_owned() } else { code.to_owned() }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tracks_people() {
      assert_eq!(tracked(" 5, x,7,5 "), vec![5, 7]);
      assert_eq!(toggle("5,7", 9), ("5,7,9".to_owned(), true));
      assert_eq!(toggle("5,7", 5), ("7".to_owned(), false));
      assert_eq!(toggle("", 3), ("3".to_owned(), true));
   }

   #[test]
   fn builds_urls_and_checks() {
      assert_eq!(url_encode("a b&ü"), "a%20b%26%C3%BC");
      assert!(google_url("de", "hi there").ends_with("tl=de&dt=t&q=hi%20there"));
      assert_eq!(base_language("pt-BR"), "pt");
      assert!(worth_showing("hola", "hello", "es", "en", "en"));
      assert!(!worth_showing("hello", "hello", "es", "en", "en"));
      assert!(!worth_showing("hi", "hello", "en-GB", "fr", "en"));
      assert!(!worth_showing("hallo", "hello", "de", "de", "en"));
      assert_eq!(target_or_default(" "), "en");
   }
}
