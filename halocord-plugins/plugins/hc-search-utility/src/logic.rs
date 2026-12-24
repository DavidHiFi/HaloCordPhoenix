//! Search links and Urban Dictionary answers. Kept free of the SDK so it tests on the host.

/// Web search engines by name and link, `{query}` marking where the words go.
pub const ENGINES: [(&str, &str); 11] = [
   ("Google", "https://google.com/search?q={query}"),
   ("DuckDuckGo", "https://duckduckgo.com/?q={query}"),
   ("Brave", "https://search.brave.com/search?q={query}"),
   ("Bing", "https://www.bing.com/search?q={query}"),
   ("Yahoo", "https://search.yahoo.com/search?p={query}"),
   ("Yandex", "https://yandex.com/search/?text={query}"),
   ("GitHub", "https://github.com/search?q={query}"),
   ("Reddit", "https://www.reddit.com/search?q={query}"),
   ("Wikipedia", "https://wikipedia.org/w/index.php?search={query}"),
   ("Startpage", "https://www.startpage.com/sp/search?query={query}"),
   ("searX", "https://searx.thegpm.org/search?q={query}"),
];

/// Reverse image search engines, the picture's link added to the end.
pub const IMAGE_ENGINES: [(&str, &str); 7] = [
   ("Google Lens", "https://lens.google.com/uploadbyurl?url="),
   ("Yandex", "https://yandex.com/images/search?rpt=imageview&url="),
   ("SauceNAO", "https://saucenao.com/search.php?url="),
   ("IQDB", "https://iqdb.org/?url="),
   ("Bing", "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:"),
   ("TinEye", "https://www.tineye.com/search?url="),
   ("ImgOps", "https://imgops.com/start?url="),
];

/// `text` made safe inside a link.
pub fn encode(text: &str) -> String {
   let mut out = String::new();
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// `template` with the query put in, at `{query}` or else at the end.
pub fn search_link(template: &str, query: &str) -> Option<String> {
   let template = template.trim();
   if !template.starts_with("https://") && !template.starts_with("http://") {
      return None;
   }
   let query = encode(query.trim());
   Some(if template.contains("{query}") {
      template.replace("{query}", &query)
   } else {
      format!("{template}{query}")
   })
}

/// Whether a file looks like a picture, by its type or its name.
pub fn is_picture(content_type: Option<&str>, name: &str) -> bool {
   if let Some(kind) = content_type {
      return kind.starts_with("image/");
   }
   let name = name.to_lowercase();
   let name = name.split(['?', '#']).next().unwrap_or_default();
   [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp"].iter().any(|end| name.ends_with(end))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
   pub word:       String,
   pub definition: String,
   pub example:    String,
   pub link:       String,
   pub up:         i64,
   pub down:       i64,
}

/// The best liked of the first `look` definitions.
pub fn best(definitions: &[Definition], look: usize) -> Option<&Definition> {
   definitions.iter().take(look.max(1)).max_by_key(|definition| definition.up - definition.down)
}

/// Urban Dictionary's `[word]` links as plain words, trimmed to `most` letters.
fn plain(text: &str, most: usize) -> String {
   let text: String = text.chars().filter(|letter| !matches!(letter, '[' | ']' | '\r')).collect();
   let text = text.trim();
   if text.chars().count() <= most {
      return text.to_owned();
   }
   let cut: String = text.chars().take(most).collect();
   format!("{}...", cut.trim_end())
}

/// The reply for a definition, kept under Discord's 2000 letters.
pub fn card(definition: &Definition) -> String {
   let word = plain(&definition.word, 100);
   let mut out = format!("**{word}**\n{}", plain(&definition.definition, 1200));
   let example = plain(&definition.example, 400);
   if !example.is_empty() {
      let quoted: Vec<String> = example.lines().map(|line| format!("> *{line}*")).collect();
      out.push_str(&format!("\n{}", quoted.join("\n")));
   }
   out.push_str(&format!("\n{} up, {} down", definition.up, definition.down));
   if definition.link.starts_with("https://") {
      out.push_str(&format!("  <{}>", definition.link));
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_links() {
      assert_eq!(
         search_link(ENGINES[0].1, " a&b c/é "),
         Some("https://google.com/search?q=a%26b%20c%2F%C3%A9".to_owned())
      );
      assert_eq!(
         search_link(IMAGE_ENGINES[3].1, "https://x.test/p.png"),
         Some("https://iqdb.org/?url=https%3A%2F%2Fx.test%2Fp.png".to_owned())
      );
      assert_eq!(search_link("javascript:alert(1)//{query}", "x"), None);
   }

   #[test]
   fn spots_pictures() {
      assert!(is_picture(Some("image/png"), "x"));
      assert!(!is_picture(Some("video/mp4"), "x.png"));
      assert!(is_picture(None, "https://x.test/A.JPG?size=1"));
      assert!(!is_picture(None, "notes.txt"));
   }

   fn definition(word: &str, up: i64, down: i64) -> Definition {
      Definition {
         word: word.to_owned(),
         definition: "a [thing]".to_owned(),
         example: "one\ntwo".to_owned(),
         link: "https://u.test/1".to_owned(),
         up,
         down,
      }
   }

   #[test]
   fn picks_the_best() {
      let all = [definition("a", 5, 1), definition("b", 50, 2), definition("c", 900, 0)];
      assert_eq!(best(&all, 2).map(|found| found.word.as_str()), Some("b"));
      assert_eq!(best(&all, 0).map(|found| found.word.as_str()), Some("a"));
      assert!(best(&[], 5).is_none());
   }

   #[test]
   fn writes_the_card() {
      assert_eq!(
         card(&definition("yeet", 3, 1)),
         "**yeet**\na thing\n> *one*\n> *two*\n3 up, 1 down  <https://u.test/1>"
      );
      let long = Definition { definition: "x".repeat(5000), ..definition("w", 0, 0) };
      assert!(card(&long).chars().count() < 2000);
   }
}
