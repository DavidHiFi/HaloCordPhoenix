//! Search links and message text clean-up for Replace Google Search.

/// The engines the original offers, in its order.
pub const ENGINES: [(&str, &str); 11] = [
   ("Google", "https://www.google.com/search?q="),
   ("DuckDuckGo", "https://duckduckgo.com/?q="),
   ("Brave", "https://search.brave.com/search?q="),
   ("Bing", "https://www.bing.com/search?q="),
   ("Yahoo", "https://search.yahoo.com/search?p="),
   ("Yandex", "https://yandex.com/search/?text="),
   ("GitHub", "https://github.com/search?q="),
   ("Reddit", "https://www.reddit.com/search?q="),
   ("Wikipedia", "https://wikipedia.org/w/index.php?search="),
   ("Startpage", "https://www.startpage.com/sp/search?query="),
   ("Kagi", "https://kagi.com/search?q="),
];

/// Longest search text sent to an engine, in characters.
pub const LONGEST: usize = 500;

/// The engine list: the built-in ones, then the custom one when it has a name and a link.
pub fn engines(custom_name: &str, custom_url: &str) -> Vec<(String, String)> {
   let mut list: Vec<(String, String)> =
      ENGINES.iter().map(|(name, url)| ((*name).to_owned(), (*url).to_owned())).collect();
   let (name, url) = (custom_name.trim(), custom_url.trim());
   if !name.is_empty() && is_web(url) {
      list.retain(|(old, _)| !old.eq_ignore_ascii_case(name));
      list.push((name.to_owned(), url.to_owned()));
   }
   list
}

/// The one engine to use when the menu is replaced by a single row, if the setting names one
/// that exists.
pub fn replacement(choice: &str, custom_name: &str, list: &[(String, String)]) -> Option<usize> {
   let wanted = match choice.trim() {
      "" | "off" => return None,
      "custom" => custom_name.trim(),
      other => other,
   };
   list.iter().position(|(name, _)| name.eq_ignore_ascii_case(wanted))
}

/// Whether a link is http or https, so only web pages are opened.
pub fn is_web(url: &str) -> bool {
   let lower = url.to_ascii_lowercase();
   (lower.starts_with("https://") || lower.starts_with("http://")) && url.len() > "https://".len()
}

/// The search link: the engine's link followed by the text, encoded the way the browser's
/// `encodeURIComponent` does.
pub fn link(engine: &str, text: &str) -> String {
   let mut out = String::with_capacity(engine.len() + text.len() * 3);
   out.push_str(engine);
   for byte in text.trim().bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
            out.push(byte as char);
         },
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// Message text made fit for a search: mentions and channel links dropped, custom emoji
/// turned into their names, timestamps and markdown marks removed, spaces squeezed, and cut to
/// `LONGEST` characters.
pub fn clean(content: &str) -> String {
   let mut out = String::with_capacity(content.len());
   let mut rest = content;
   while let Some(start) = rest.find('<') {
      out.push_str(&rest[..start]);
      let tail = &rest[start..];
      match tail.find('>') {
         Some(end) => {
            out.push_str(&markup(&tail[1..end]).unwrap_or_else(|| tail[..=end].to_owned()));
            rest = &tail[end + 1..];
         },
         None => {
            out.push_str(tail);
            rest = "";
         },
      }
   }
   out.push_str(rest);
   let plain: String = out.chars().filter(|ch| !matches!(ch, '*' | '_' | '`' | '~' | '|' | '>')).collect();
   let squeezed = plain.split_whitespace().collect::<Vec<_>>().join(" ");
   squeezed.chars().take(LONGEST).collect()
}

/// What one `<...>` piece of Discord markup becomes: nothing for mentions, channels, roles,
/// commands and timestamps, the name for custom emoji, the link itself for `<https://...>`.
fn markup(inside: &str) -> Option<String> {
   if inside.starts_with('@') || inside.starts_with('#') || inside.starts_with("t:") || inside.starts_with("id:") {
      return Some(String::new());
   }
   if let Some(command) = inside.strip_prefix('/') {
      return command.split_once(':').map(|(name, _)| format!("/{name}"));
   }
   let emoji = inside.strip_prefix("a:").or_else(|| inside.strip_prefix(':'));
   if let Some(emoji) = emoji
      && let Some((name, id)) = emoji.split_once(':')
      && !id.is_empty()
      && id.bytes().all(|byte| byte.is_ascii_digit())
   {
      return Some(name.to_owned());
   }
   if is_web(inside) {
      return Some(inside.to_owned());
   }
   None
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn links_encode_like_the_browser() {
      assert_eq!(link("https://duckduckgo.com/?q=", "  hello world & co  "), "https://duckduckgo.com/?q=hello%20world%20%26%20co");
      assert_eq!(link("https://x.test/?q=", "a-b_c.d!e~f*g'h(i)j"), "https://x.test/?q=a-b_c.d!e~f*g'h(i)j");
      assert_eq!(link("https://x.test/?q=", "café ☃"), "https://x.test/?q=caf%C3%A9%20%E2%98%83");
      assert_eq!(link("https://x.test/?q=", "a+b/c?d=e#f"), "https://x.test/?q=a%2Bb%2Fc%3Fd%3De%23f");
   }

   #[test]
   fn cleans_discord_markup() {
      assert_eq!(clean("hey <@123456> look at <#42> **this** <:blob:987> <a:wave:654>"), "hey look at this blob wave");
      assert_eq!(clean("<@&5> `rust` ~~old~~ <t:1700000000:R> ||secret||"), "rust old secret");
      assert_eq!(clean("> quoted\nline   two"), "quoted line two");
      assert_eq!(clean("see <https://example.com/a> and </ban:111>"), "see https://example.com/a and /ban");
      assert_eq!(clean("1 < 2 and 3 > 2"), "1 < 2 and 3 2");
      assert_eq!(clean(&"word ".repeat(200)).chars().count(), LONGEST);
   }

   #[test]
   fn custom_engine_joins_or_replaces() {
      assert_eq!(engines("", "").len(), 11);
      let list = engines("Ecosia", "https://www.ecosia.org/search?q=");
      assert_eq!(list.len(), 12);
      assert_eq!(list[11].0, "Ecosia");
      let list = engines("google", "https://google.test/?q=");
      assert_eq!(list.len(), 11);
      assert_eq!(list[10].1, "https://google.test/?q=");
      assert_eq!(engines("Bad", "javascript:alert(1)").len(), 11);
      assert_eq!(engines("Bad", "file:///c:/x").len(), 11);
   }

   #[test]
   fn picks_the_replacement_engine() {
      let list = engines("Ecosia", "https://www.ecosia.org/search?q=");
      assert_eq!(replacement("off", "Ecosia", &list), None);
      assert_eq!(replacement("", "Ecosia", &list), None);
      assert_eq!(replacement("Kagi", "Ecosia", &list), Some(10));
      assert_eq!(replacement("custom", "Ecosia", &list), Some(11));
      assert_eq!(replacement("custom", "", &engines("", "")), None);
   }
}
