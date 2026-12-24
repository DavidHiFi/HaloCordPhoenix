//! The search link GoogleThat sends.

/// Every engine the original offered, and the start of its search URL.
pub const ENGINES: [(&str, &str); 10] = [
   ("Google", "https://www.google.com/search?q="),
   ("Bing", "https://www.bing.com/search?q="),
   ("Yahoo", "https://search.yahoo.com/search?p="),
   ("DuckDuckGo", "https://duckduckgo.com/?q="),
   ("Baidu", "https://www.baidu.com/s?wd="),
   ("Yandex", "https://yandex.com/search/?text="),
   ("Ecosia", "https://www.ecosia.org/search?q="),
   ("Ask", "https://www.ask.com/web?q="),
   ("AOL", "https://search.aol.com/aol/search?q="),
   ("LetMeGoogleThatForYou", "https://letmegooglethat.com/?q="),
];

/// As JavaScript's `encodeURIComponent`.
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The message for `query`: a custom engine wins over the picked one, a hyperlink puts the
/// query in front, and no embed wraps the link in `<>`.
pub fn message(query: &str, engine: &str, custom: &str, hyperlink: bool, embed: bool) -> String {
   let base = if custom.trim().is_empty() { engine } else { custom.trim() };
   let url = format!("{base}{}", encode(query));
   match (hyperlink, embed) {
      (true, false) => format!("[{query}](<{url}>)"),
      (true, true) => format!("[{query}]({url})"),
      (false, false) => format!("<{url}>"),
      (false, true) => url,
   }
}

/// A command name Discord takes: lowercase letters, digits, `-` and `_`, at most 32.
pub fn command_name(typed: &str) -> String {
   let name: String = typed
      .trim()
      .trim_start_matches('/')
      .to_lowercase()
      .chars()
      .filter(|char| char.is_alphanumeric() || *char == '-' || *char == '_')
      .take(32)
      .collect();
   if name.is_empty() { "googlethat".to_owned() } else { name }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn encodes_like_javascript() {
      assert_eq!(encode("a b&c"), "a%20b%26c");
      assert_eq!(encode("é"), "%C3%A9");
      assert_eq!(encode("it's (ok)!"), "it's%20(ok)!");
   }

   #[test]
   fn builds_each_shape() {
      let google = ENGINES[0].1;
      assert_eq!(message("cats", google, "", false, true), "https://www.google.com/search?q=cats");
      assert_eq!(message("cats", google, "", false, false), "<https://www.google.com/search?q=cats>");
      assert_eq!(message("cats", google, "", true, true), "[cats](https://www.google.com/search?q=cats)");
      assert_eq!(message("cats", google, "", true, false), "[cats](<https://www.google.com/search?q=cats>)");
      assert_eq!(message("a b", google, " https://x.test/?s= ", false, true), "https://x.test/?s=a%20b");
   }

   #[test]
   fn cleans_command_names() {
      assert_eq!(command_name("/Google That"), "googlethat");
      assert_eq!(command_name("  "), "googlethat");
      assert_eq!(command_name("look-up"), "look-up");
   }
}
