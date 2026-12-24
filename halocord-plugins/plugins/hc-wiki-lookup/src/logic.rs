//! Pure helpers for Wiki Lookup, kept apart so they can be tested without the host.

/// Percent-encodes `text` the way a browser's `encodeURIComponent` does.
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      let keep = byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte);
      if keep {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The Wikipedia language code to use, falling back to English for anything odd.
pub fn language(code: &str) -> String {
   let code = code.trim().to_ascii_lowercase();
   let fine = (2..=12).contains(&code.len())
      && code.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-');
   if fine { code } else { "en".to_owned() }
}

/// The REST summary address for `query` on the `lang` Wikipedia.
pub fn summary_url(lang: &str, query: &str) -> String {
   let (lang, query) = (language(lang), encode(query.trim()));
   format!("https://{lang}.wikipedia.org/api/rest_v1/page/summary/{query}")
}

/// The plain article address, used when the answer has none.
pub fn page_url(lang: &str, query: &str) -> String {
   let (lang, query) = (language(lang), encode(&query.trim().replace(' ', "_")));
   format!("https://{lang}.wikipedia.org/wiki/{query}")
}

/// What came back from Wikipedia, reduced to what the reply needs.
pub struct Summary {
   pub kind:    Option<String>,
   pub title:   Option<String>,
   pub extract: Option<String>,
   pub url:     Option<String>,
}

/// The reply text for a lookup of `query`.
pub fn reply(query: &str, lang: &str, summary: &Summary) -> String {
   let query = query.trim();
   let extract = summary.extract.as_deref().map(str::trim).unwrap_or("");
   if summary.kind.as_deref() == Some("disambiguation") || extract.is_empty() {
      return format!("**{query}** is ambiguous. Try being more specific.");
   }
   let title = summary.title.as_deref().unwrap_or(query);
   let url = summary.url.clone().unwrap_or_else(|| page_url(lang, query));
   format!("📚 **{title}**\n{extract}\n<{url}>")
}

/// The reply when Wikipedia has no article for `query`.
pub fn not_found(query: &str) -> String {
   format!("No Wikipedia article found for **{}**.", query.trim())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn encodes_like_a_browser() {
      assert_eq!(encode("Rust (language)"), "Rust%20(language)");
      assert_eq!(encode("a/b?c&d"), "a%2Fb%3Fc%26d");
      assert_eq!(encode("café"), "caf%C3%A9");
   }

   #[test]
   fn odd_languages_fall_back() {
      assert_eq!(language(" DE "), "de");
      assert_eq!(language("zh-yue"), "zh-yue");
      assert_eq!(language("evil.com/"), "en");
      assert_eq!(language(""), "en");
   }

   #[test]
   fn builds_the_summary_address() {
      assert_eq!(
         summary_url("en", " Ada Lovelace "),
         "https://en.wikipedia.org/api/rest_v1/page/summary/Ada%20Lovelace"
      );
   }

   #[test]
   fn formats_a_found_article() {
      let summary = Summary {
         kind:    Some("standard".to_owned()),
         title:   Some("Ada Lovelace".to_owned()),
         extract: Some("An English mathematician.".to_owned()),
         url:     None,
      };
      assert_eq!(
         reply("ada lovelace", "en", &summary),
         "📚 **Ada Lovelace**\nAn English mathematician.\n\
          <https://en.wikipedia.org/wiki/ada_lovelace>"
      );
   }

   #[test]
   fn flags_ambiguous_answers() {
      let summary = Summary {
         kind:    Some("disambiguation".to_owned()),
         title:   None,
         extract: Some("x".to_owned()),
         url:     None,
      };
      let text = reply("Mercury", "en", &summary);
      assert_eq!(text, "**Mercury** is ambiguous. Try being more specific.");
      let empty = Summary { kind: None, title: None, extract: None, url: None };
      assert!(reply("Mercury", "en", &empty).contains("ambiguous"));
   }
}
