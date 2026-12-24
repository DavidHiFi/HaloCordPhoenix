use std::borrow::Cow;

/// Returns a sole HTTP(S) link when the message cannot refer to several links.
#[must_use]
pub fn standalone_link(content: &str) -> Option<&str> {
   let trimmed = content.trim();
   let trimmed = if let Some(markdown) = trimmed.strip_prefix('[') {
      let (label, target) = markdown.split_once("](")?;
      let target = target.strip_suffix(')')?;
      // Only take a complete, simple link when there is no clicked target to disambiguate it.
      if label.is_empty() || label.contains(['[', ']', '\\']) || target.contains(['(', ')', '\\']) {
         return None;
      }
      target
   } else {
      trimmed
   };
   let url = trimmed
      .strip_prefix('<')
      .and_then(|inner| inner.strip_suffix('>'))
      .unwrap_or(trimmed);
   web_link(url)
}

fn web_link(url: &str) -> Option<&str> {
   if url.chars().any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>')) {
      return None;
   }

   let (scheme, rest) = url.split_once("://")?;
   if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
      return None;
   }

   let host = rest.split(['/', '?', '#']).next()?;
   (!host.is_empty()).then_some(url)
}

fn usable_url(url: String) -> Option<String> {
   let trimmed = url.trim();
   web_link(trimmed)?;
   if trimmed.len() == url.len() { Some(url) } else { Some(trimmed.to_owned()) }
}

/// Returns the preferred usable link, preserving Discord's download parameters.
#[must_use]
pub fn media_url(
   prefer_proxy: bool,
   direct: impl FnOnce() -> Option<String>,
   proxy: impl FnOnce() -> Option<String>,
) -> Option<String> {
   if prefer_proxy {
      proxy().and_then(usable_url).or_else(|| direct().and_then(usable_url))
   } else {
      direct().and_then(usable_url).or_else(|| proxy().and_then(usable_url))
   }
}

pub struct MediaLink {
   pub url:  String,
   pub name: Option<String>,
}

impl MediaLink {
   #[must_use]
   pub fn picker_label(&self, index: usize) -> String {
      let name = self.name.as_deref().map(str::trim).filter(|name| !name.is_empty());
      format!("{}. {}", index + 1, name.unwrap_or_else(|| file_label(&self.url)))
   }
}

fn file_label(url: &str) -> &str {
   let without_parameters = url.split(['?', '#']).next().unwrap_or_default();
   without_parameters
      .split_once("://")
      .and_then(|(_, rest)| rest.split_once('/'))
      .and_then(|(_, path)| path.rsplit('/').find(|part| !part.is_empty()))
      .unwrap_or("Media")
}

/// Keeps the first occurrence of each URL and reports when `limit` links have been found.
pub fn extend_distinct(
   links: &mut Vec<MediaLink>,
   candidates: impl IntoIterator<Item = MediaLink>,
   limit: usize,
) -> bool {
   if links.len() >= limit {
      return true;
   }
   for link in candidates {
      if !links.iter().any(|seen| seen.url == link.url) {
         links.push(link);
         if links.len() == limit {
            return true;
         }
      }
   }
   false
}

/// Joins links that have already been checked and deduplicated.
#[must_use]
pub fn joined_links<'a>(links: &'a [MediaLink], separator: &str) -> Option<Cow<'a, str>> {
   let (first, rest) = links.split_first()?;
   if rest.is_empty() {
      return Some(Cow::Borrowed(&first.url));
   }
   let size = links.iter().map(|link| link.url.len()).sum::<usize>() + rest.len() * separator.len();
   let mut text = String::with_capacity(size);
   text.push_str(&first.url);
   for link in rest {
      text.push_str(separator);
      text.push_str(&link.url);
   }
   Some(Cow::Owned(text))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn copies_the_exact_url_including_query_and_fragment() {
      let url = "https://example.test/photo?size=large&format=png#preview";
      assert_eq!(standalone_link(url), Some(url));
   }

   #[test]
   fn unwraps_discord_preview_suppression_and_preserves_case() {
      assert_eq!(standalone_link("  <HTTP://example.test/Photo>\n"), Some("HTTP://example.test/Photo"));
   }

   #[test]
   fn copies_the_destination_of_a_single_labelled_link() {
      assert_eq!(
         standalone_link("[View photo](https://example.test/photo?size=large#preview)"),
         Some("https://example.test/photo?size=large#preview")
      );
   }

   #[test]
   fn hides_the_action_when_the_message_has_no_unambiguous_link() {
      for content in [
         "",
         "https://",
         "https:///missing-host",
         "ftp://example.test/file",
         "look https://example.test/",
         "https://one.test https://two.test",
         "look [caption](https://example.test)",
         "[one](https://one.test) [two](https://two.test)",
         "[one](https://one.test)and[another](https://two.test)",
         "[caption](https://example.test/path))",
         "<https://example.test",
      ] {
         assert_eq!(standalone_link(content), None, "{content:?}");
      }
   }

   #[test]
   fn keeps_the_preferred_url_with_its_original_query_and_fragment() {
      let direct = "https://cdn.example.test/photo.png?ex=abc&is=def&hm=a%2Bb#full";
      let proxy = "https://media.example.test/photo.png?width=640&format=webp";
      let link = media_url(false, || Some(direct.to_owned()), || panic!("unused proxy"));
      assert_eq!(link.as_deref(), Some(direct));
      let link = media_url(true, || panic!("unused direct URL"), || Some(proxy.to_owned()));
      assert_eq!(link.as_deref(), Some(proxy));
   }

   #[test]
   fn falls_back_when_the_preferred_url_is_unusable() {
      let url = "https://cdn.example.test/photo.png?ex=abc&hm=def";
      let link = media_url(true, || Some(format!(" {url} ")), || Some(" \t".to_owned()));
      assert_eq!(link.as_deref(), Some(url));
      let link = media_url(false, || None, || Some(url.to_owned()));
      assert_eq!(link.as_deref(), Some(url));
      let link = media_url(false, || Some("https:///no-host".to_owned()), || Some(url.to_owned()));
      assert_eq!(link.as_deref(), Some(url));
      assert_eq!(media_url(false, || Some("blocked".to_owned()), || Some(" ".to_owned())), None);
   }

   fn link(url: &str, name: Option<&str>) -> MediaLink {
      MediaLink {
         url:  url.to_owned(),
         name: name.map(str::to_owned),
      }
   }

   #[test]
   fn keeps_attachment_names_and_link_order_through_duplicate_previews() {
      let first = "https://media.example.test/attachments/1/cat.png?width=640";
      let second = "https://media.example.test/attachments/2/cat.png?width=640";
      let mut links = Vec::new();
      assert!(!extend_distinct(
         &mut links,
         [link(first, Some("Cat photo.png")), link(second, Some("Cat photo.png"))],
         usize::MAX,
      ));
      assert!(!extend_distinct(&mut links, [link(first, None)], usize::MAX));
      assert_eq!(links.len(), 2);
      assert_eq!(links[0].picker_label(0), "1. Cat photo.png");
      assert_eq!(links[1].picker_label(1), "2. Cat photo.png");
      assert_eq!(links[0].url, first);
      assert_eq!(links[1].url, second);
   }

   #[test]
   fn stops_reading_at_the_requested_number_of_distinct_links() {
      let one = "https://example.test/one";
      let two = "https://example.test/two";
      let mut links = Vec::new();
      let candidates = [link(one, None), link(one, None), link(two, None)]
         .into_iter()
         .chain(std::iter::from_fn(|| panic!("read past the second distinct link")));
      assert!(extend_distinct(&mut links, candidates, 2));
      assert_eq!(links.len(), 2);
   }

   #[test]
   fn picker_omits_parameters_and_uses_a_fallback_for_a_missing_filename() {
      assert_eq!(file_label("https://example.test/a/cat.png?size=123#page"), "cat.png");
      assert_eq!(file_label("https://example.test/b/dog.mp4#x"), "dog.mp4");
      let invalid_name = link("https://example.test/#photo", Some(" "));
      assert_eq!(invalid_name.picker_label(0), "1. Media");
   }

   #[test]
   fn joins_unique_urls_exactly_and_borrows_a_single_url() {
      let first = "https://example.test/cat.png?hm=a%2Bb";
      let second = "https://example.test/dog.mp4#part";
      let links = [link(first, None), link(second, None)];
      assert_eq!(joined_links(&[], "\n"), None);
      assert!(matches!(joined_links(&links[..1], "\n"), Some(Cow::Borrowed(url)) if url == first));
      assert_eq!(joined_links(&links, "\n").as_deref(), Some(format!("{first}\n{second}").as_str()));
      assert_eq!(joined_links(&links, " ").as_deref(), Some(format!("{first} {second}").as_str()));
   }
}
