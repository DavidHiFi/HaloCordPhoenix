//! Which links in a message lack an embed, with no Discord calls.

/// The web links in `text`, in order and without repeats: `http` and `https` only, without
/// ones hidden in `<...>` (Discord shows no embed for those, on purpose), cut at whitespace and
/// at a closing bracket or trailing punctuation.
#[must_use]
pub fn links(text: &str) -> Vec<String> {
   let mut found: Vec<String> = Vec::new();
   let mut rest = text;
   while let Some(start) = find_scheme(rest) {
      let before = &rest[..start];
      let tail = &rest[start..];
      let end = tail
         .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '|' | '`'))
         .unwrap_or(tail.len());
      let mut link = &tail[..end];
      link = trim_end(link);
      let suppressed = before.ends_with('<');
      let host_part = link.split("://").nth(1).unwrap_or_default();
      if !suppressed && !host_part.is_empty() && !found.iter().any(|seen| seen == link) {
         found.push(link.to_owned());
      }
      rest = &tail[end.max(1)..];
   }
   found
}

fn find_scheme(text: &str) -> Option<usize> {
   let lower = text.to_ascii_lowercase();
   match (lower.find("https://"), lower.find("http://")) {
      (Some(a), Some(b)) => Some(a.min(b)),
      (a, b) => a.or(b),
   }
}

/// A link without the punctuation that usually ends the sentence around it, and without a
/// closing bracket it doesn't open itself (as in `(see https://a.b/c)`).
fn trim_end(mut link: &str) -> &str {
   loop {
      let Some(last) = link.chars().last() else { return link };
      let unbalanced = match last {
         ')' => link.matches('(').count() < link.matches(')').count(),
         ']' => link.matches('[').count() < link.matches(']').count(),
         '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' | '~' => true,
         _ => false,
      };
      if !unbalanced {
         return link;
      }
      link = &link[..link.len() - last.len_utf8()];
   }
}

/// `url` without a trailing slash and fragment, so `https://a.b/` and `https://a.b` match.
fn same(url: &str) -> String {
   let url = url.split('#').next().unwrap_or_default();
   url.trim_end_matches('/').to_ascii_lowercase()
}

/// The links of `links` that no embed of `embedded` (their `url`s) shows yet, at most `max`.
#[must_use]
pub fn missing(links: &[String], embedded: &[String], max: usize) -> Vec<String> {
   links
      .iter()
      .filter(|link| !embedded.iter().any(|url| same(url) == same(link)))
      .take(max)
      .cloned()
      .collect()
}

/// `text` as a JSON string.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// `items` as a JSON array of strings.
#[must_use]
pub fn json_strings(items: &[String]) -> String {
   let inner: Vec<String> = items.iter().map(|item| json_string(item)).collect();
   format!("[{}]", inner.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn json_strings_escape() {
      assert_eq!(json_string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
      assert_eq!(json_strings(&strings(&["https://a.example", "x"])), "[\"https://a.example\",\"x\"]");
      assert_eq!(json_strings(&[]), "[]");
   }

   fn strings(items: &[&str]) -> Vec<String> {
      items.iter().map(|item| (*item).to_owned()).collect()
   }

   #[test]
   fn finds_links_in_order_once() {
      assert_eq!(
         links("look https://a.example/x and http://b.example then https://a.example/x"),
         strings(&["https://a.example/x", "http://b.example"])
      );
   }

   #[test]
   fn skips_links_in_angle_brackets() {
      assert_eq!(links("<https://a.example/x> https://b.example"), strings(&["https://b.example"]));
   }

   #[test]
   fn trims_sentence_punctuation_and_stray_brackets() {
      assert_eq!(links("see https://a.example/x."), strings(&["https://a.example/x"]));
      assert_eq!(links("(see https://a.example/x)"), strings(&["https://a.example/x"]));
      assert_eq!(
         links("https://en.example/wiki/Rust_(language)"),
         strings(&["https://en.example/wiki/Rust_(language)"])
      );
      assert_eq!(links("**https://a.example**"), strings(&["https://a.example"]));
   }

   #[test]
   fn ignores_a_bare_scheme_and_other_schemes() {
      assert!(links("https:// nothing").is_empty());
      assert!(links("ftp://a.example").is_empty());
      assert!(links("").is_empty());
   }

   #[test]
   fn upper_case_schemes_count() {
      assert_eq!(links("HTTPS://A.example"), strings(&["HTTPS://A.example"]));
   }

   #[test]
   fn missing_leaves_out_embedded_links_and_caps() {
      let found = strings(&["https://a.example/", "https://b.example", "https://c.example", "https://d.example"]);
      let embedded = strings(&["https://a.example"]);
      assert_eq!(
         missing(&found, &embedded, 2),
         strings(&["https://b.example", "https://c.example"])
      );
      assert_eq!(missing(&found, &[], 3).len(), 3);
   }
}
