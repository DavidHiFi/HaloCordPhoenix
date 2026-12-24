//! Which files and links go under a spoiler. Kept free of the SDK so it tests on the host.

/// The comma separated words in a setting, trimmed, empty ones dropped.
pub fn list(raw: &str) -> Vec<String> {
   raw.split(',').map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// Whether `name` holds any of `words`, matched exactly as the original did.
pub fn hit(name: &str, words: &[String]) -> bool {
   !name.is_empty() && words.iter().any(|word| name.contains(word.as_str()))
}

/// Whether a link embed of `kind` at `url` should be hidden.
pub fn link_hit(url: &str, kind: &str, words: &[String], gifs_only: bool) -> bool {
   hit(url, words) && (!gifs_only || kind == "gifv")
}

/// `content` with every bare copy of each of `links` wrapped in `||`, or none when nothing
/// changed. A link already inside a spoiler is left as it is.
pub fn spoil(content: &str, links: &[String]) -> Option<String> {
   let mut out = content.to_owned();
   let mut changed = false;
   for link in links.iter().filter(|link| !link.is_empty()) {
      let mut next = String::with_capacity(out.len() + 4);
      let mut rest = out.as_str();
      while let Some(at) = rest.find(link.as_str()) {
         let (before, after) = rest.split_at(at);
         next.push_str(before);
         let wrapped = next.ends_with("||") && after[link.len()..].starts_with("||");
         if wrapped {
            next.push_str(link);
         } else {
            next.push_str("||");
            next.push_str(link);
            next.push_str("||");
            changed = true;
         }
         rest = &after[link.len()..];
      }
      next.push_str(rest);
      out = next;
   }
   changed.then_some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn words(raw: &str) -> Vec<String> {
      list(raw)
   }

   #[test]
   fn lists_split_on_commas() {
      assert_eq!(words(" spider , ,gore"), vec!["spider".to_owned(), "gore".to_owned()]);
      assert!(words("").is_empty());
   }

   #[test]
   fn names_match_exactly() {
      let list = words("spider");
      assert!(hit("big_spider.png", &list));
      assert!(!hit("big_Spider.png", &list));
      assert!(!hit("", &list));
      assert!(!hit("spider.png", &[]));
   }

   #[test]
   fn gif_only_skips_other_links() {
      let list = words("tenor.com");
      assert!(link_hit("https://tenor.com/view/a", "gifv", &list, true));
      assert!(!link_hit("https://tenor.com/view/a", "article", &list, true));
      assert!(link_hit("https://tenor.com/view/a", "article", &list, false));
      assert!(!link_hit("https://example.com/a", "gifv", &list, false));
   }

   #[test]
   fn spoils_each_copy_once() {
      let link = "https://tenor.com/view/a".to_owned();
      let text = "look https://tenor.com/view/a and https://tenor.com/view/a";
      let out = spoil(text, &[link.clone()]);
      assert_eq!(
         out.as_deref(),
         Some("look ||https://tenor.com/view/a|| and ||https://tenor.com/view/a||")
      );
      assert_eq!(spoil("||https://tenor.com/view/a||", &[link.clone()]), None);
      assert_eq!(spoil("nothing here", &[link]), None);
   }
}
