//! Picks where the yuri picture comes from. Kept free of the SDK so it tests on the host.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   /// `{"link": "..."}`
   Link,
   /// A list of posts with `file_url`, `large_file_url` or `sample_url`.
   Booru,
   /// A list of posts with `directory` and `image`, served from tbib.org.
   Tbib,
}

pub struct Source {
   pub name: &'static str,
   pub url:  &'static str,
   pub kind: Kind,
}

pub const SOURCES: [Source; 5] = [
   Source {
      name: "PurrBot",
      url:  "https://api.purrbot.site/v2/img/nsfw/yuri/gif",
      kind: Kind::Link,
   },
   Source {
      name: "Danbooru",
      url:  "https://danbooru.donmai.us/posts.json?tags=yuri+solo+rating%3Ageneral&limit=20",
      kind: Kind::Booru,
   },
   Source {
      name: "Safebooru",
      url:  concat!(
         "https://safebooru.org/index.php?page=dapi&s=post&q=index",
         "&json=1&limit=20&tags=yuri+solo"
      ),
      kind: Kind::Booru,
   },
   Source {
      name: "XBooru",
      url:  "https://xbooru.com/index.php?page=dapi&s=post&q=index&tags=yuri+solo&limit=20&json=1",
      kind: Kind::Booru,
   },
   Source {
      name: "TBIB",
      url:  "https://tbib.org/index.php?page=dapi&s=post&q=index&tags=yuri+solo&limit=20&json=1",
      kind: Kind::Tbib,
   },
];

/// One step of xorshift64, enough to shuffle five sources and pick a post.
pub fn next(state: &mut u64) -> u64 {
   let mut x = if *state == 0 { 0x9e37_79b9_7f4a_7c15 } else { *state };
   x ^= x << 13;
   x ^= x >> 7;
   x ^= x << 17;
   *state = x;
   x
}

/// A number below `len`, or 0 when `len` is 0.
pub fn below(state: &mut u64, len: usize) -> usize {
   if len == 0 {
      return 0;
   }
   usize::try_from(next(state) % len as u64).unwrap_or(0)
}

/// The order to try the sources in.
pub fn order(seed: u64, len: usize) -> Vec<usize> {
   let mut state = seed;
   let mut out: Vec<usize> = (0..len).collect();
   for at in (1..len).rev() {
      let other = below(&mut state, at + 1);
      out.swap(at, other);
   }
   out
}

pub fn tbib(directory: &str, image: &str) -> Option<String> {
   let ok = |part: &str| {
      !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
   };
   (ok(directory) && ok(image)).then(|| format!("https://tbib.org/images/{directory}/{image}"))
}

pub fn web_link(text: &str) -> Option<String> {
   let text = text.trim();
   (text.starts_with("https://") && !text.contains(char::is_whitespace)).then(|| text.to_owned())
}

pub fn preview(url: &str, source: &str) -> String {
   format!("{url}\n-# Source: {source}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn shuffles_every_source_once() {
      for seed in [0, 1, 42, u64::MAX] {
         let mut got = order(seed, SOURCES.len());
         got.sort_unstable();
         assert_eq!(got, (0..SOURCES.len()).collect::<Vec<_>>());
      }
      assert_eq!(below(&mut 5, 0), 0);
      assert!(below(&mut 5, 3) < 3);
   }

   #[test]
   fn builds_links() {
      assert_eq!(tbib("12", "a.png").as_deref(), Some("https://tbib.org/images/12/a.png"));
      assert_eq!(tbib("../x", "a.png"), None);
      assert_eq!(web_link(" https://a.test/b.gif "), Some("https://a.test/b.gif".to_owned()));
      assert_eq!(web_link("http://a.test"), None);
      assert_eq!(preview("https://a.test", "PurrBot"), "https://a.test\n-# Source: PurrBot");
      assert!(SOURCES.iter().all(|source| source.url.starts_with("https://")));
   }
}
