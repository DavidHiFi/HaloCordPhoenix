//! The picture sources, each locked to its safe rating.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
   Danbooru,
   Safebooru,
   Konachan,
   Yandere,
}

impl Source {
   #[cfg(test)]
   pub const ALL: [Self; 4] = [Self::Danbooru, Self::Safebooru, Self::Konachan, Self::Yandere];

   #[must_use]
   pub const fn name(self) -> &'static str {
      match self {
         Self::Danbooru => "Danbooru",
         Self::Safebooru => "Safebooru",
         Self::Konachan => "Konachan",
         Self::Yandere => "Yande.re",
      }
   }

   /// The rating tag the search always carries, whatever tags were set.
   const fn lock(self) -> &'static str {
      match self {
         Self::Danbooru => "rating:general",
         Self::Safebooru => "",
         Self::Konachan | Self::Yandere => "rating:s",
      }
   }

   /// A search for up to 20 posts with `tags`, rating tags in them dropped and the lock added.
   #[must_use]
   pub fn url(self, tags: &str) -> String {
      let mut words: Vec<&str> =
         tags.split_whitespace().filter(|tag| !tag.trim_start_matches('-').to_ascii_lowercase().starts_with("rating:")).collect();
      if !self.lock().is_empty() {
         words.push(self.lock());
      }
      let tags = words.iter().map(|tag| encode(tag)).collect::<Vec<_>>().join("+");
      match self {
         Self::Danbooru => format!("https://danbooru.donmai.us/posts.json?limit=20&tags={tags}"),
         Self::Safebooru => format!("https://safebooru.org/index.php?page=dapi&s=post&q=index&json=1&limit=20&tags={tags}"),
         Self::Konachan => format!("https://konachan.net/post.json?limit=20&tags={tags}"),
         Self::Yandere => format!("https://yande.re/post.json?limit=20&tags={tags}"),
      }
   }
}

fn encode(tag: &str) -> String {
   let mut out = String::new();
   for byte in tag.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~()".contains(&byte) {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// Whether a post's rating is one of the safe ones. A post with no rating is skipped.
#[must_use]
pub fn safe(rating: Option<&str>) -> bool {
   matches!(rating.map(str::to_ascii_lowercase).as_deref(), Some("g" | "general" | "s" | "safe"))
}

/// A full link from what a source gives, which can start with `//`.
#[must_use]
pub fn absolute(link: &str) -> Option<String> {
   let link = link.trim();
   if link.starts_with("https://") {
      Some(link.to_owned())
   } else if let Some(rest) = link.strip_prefix("//") {
      Some(format!("https://{rest}"))
   } else {
      link.strip_prefix("http://").map(|rest| format!("https://{rest}"))
   }
}

/// A small xorshift for the source order and the post pick.
pub struct Dice(u64);

impl Dice {
   #[must_use]
   pub const fn new(seed: u64) -> Self {
      Self(seed | 1)
   }

   pub fn roll(&mut self, sides: usize) -> usize {
      self.0 ^= self.0 << 13;
      self.0 ^= self.0 >> 7;
      self.0 ^= self.0 << 17;
      #[expect(clippy::cast_possible_truncation, reason = "the result is below sides, a usize")]
      let roll = (self.0 % sides.max(1) as u64) as usize;
      roll
   }

   pub fn shuffle<T>(&mut self, items: &mut [T]) {
      for i in (1..items.len()).rev() {
         items.swap(i, self.roll(i + 1));
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn locks_every_search_to_safe() {
      assert_eq!(
         Source::Danbooru.url("otoko_no_ko solo rating:explicit"),
         "https://danbooru.donmai.us/posts.json?limit=20&tags=otoko_no_ko+solo+rating%3Ageneral"
      );
      assert_eq!(Source::Yandere.url("trap -rating:s"), "https://yande.re/post.json?limit=20&tags=trap+rating%3As");
      assert!(Source::Safebooru.url("a b").ends_with("&tags=a+b"));
      assert!(safe(Some("G")) && safe(Some("safe")) && !safe(Some("q")) && !safe(Some("e")) && !safe(None));
   }

   #[test]
   fn fixes_links_and_shuffles() {
      assert_eq!(absolute("//x.org/a.png").as_deref(), Some("https://x.org/a.png"));
      assert_eq!(absolute("http://x.org/a").as_deref(), Some("https://x.org/a"));
      assert_eq!(absolute("ftp://x"), None);
      let mut order = Source::ALL;
      Dice::new(3).shuffle(&mut order);
      assert!(Source::ALL.iter().all(|source| order.contains(source)));
   }
}
