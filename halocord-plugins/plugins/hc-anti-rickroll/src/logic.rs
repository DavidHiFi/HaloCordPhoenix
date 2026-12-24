//! Pure pieces of Anti Rickroll: pulling links out of a message and telling
//! a rickroll from an ordinary link. The known lists are the original
//! plugin's (Vencord's AntiRickroll by Vendicated and contributors).

/// Hosts that only ever serve the song.
pub const KNOWN_HOSTS: [&str; 2] = ["rickroll.link", "rickrolled.fr"];

/// YouTube video ids the original plugin knew by heart.
pub const KNOWN_VIDEO_IDS: [&str; 54] = [
   "dQw4w9WgXcQ",
   "oHg5SJYRHA0",
   "6_b7RDuLwcI",
   "G8iEMVr7GFg",
   "AyOqGRjVtls",
   "6mhmcwmgWbA",
   "SpZ2FsEfwP4",
   "H01BwSD9eyQ",
   "nrsnN23tmUA",
   "8mkofgRW1II",
   "rAx5LIul1N8",
   "sO4wVSA9UPs",
   "rrs0B_LM898",
   "doEqUhFiQS4",
   "epyRUp0BhrA",
   "uK5WDo_3s7s",
   "wzSVOcgKq04",
   "7B--1KArxow",
   "rbsPu1z3ugQ",
   "ptw2FLKXDQE",
   "E50L-JYWm3w",
   "8leAAwMIigI",
   "ByqFY-Boq5Y",
   "E4ihJMQUmUQ",
   "cjBHXvBYw5s",
   "xaazUgEKuVA",
   "TzXXHVhGXTQ",
   "Uj1ykZWtPYI",
   "EE-xtCF3T94",
   "V-_O7nl0Ii0",
   "cqF6M25kqq4",
   "0SoNH07Slj0",
   "xfr64zoBTAQ",
   "j5a0jTc9S10",
   "dPmZqsQNzGA",
   "nHRbZW097Uk",
   "BjDebmqFRuc",
   "Gc2u6AFImn8",
   "8VFzHYtOARw",
   "cSAp9sBzPbc",
   "Dx5i1t0mN78",
   "Oo0twK2ZbLU",
   "cvh0nX08nRw",
   "lXMskKTw3Bc",
   "7z_1E8VGJOw",
   "VgojnNgmgVs",
   "5wOXc03RwVA",
   "2xx_2XNxxfA",
   "lpiB2wMc49g",
   "H8ZH_mkfPUY",
   "Svj1bZz2mXw",
   "iik25wqIuFo",
   "hvL1339luv0",
   "N9w1lCZfaWI",
];

/// What a link matched, so the warning can say whose list caught it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
   /// One of the original plugin's known rickrolls.
   Known,
   /// One of the user's own custom links or video ids.
   Custom,
}

/// Splits a comma-separated setting into trimmed, nonempty pieces.
#[must_use]
pub fn list(setting: &str) -> Vec<String> {
   setting.split(',').map(str::trim).filter(|piece| !piece.is_empty()).map(str::to_owned).collect()
}

/// The links in `content`: bare ones, `[text](link)` ones and `<link>` ones,
/// with trailing sentence marks trimmed off the bare form like Discord does.
#[must_use]
pub fn urls(content: &str) -> Vec<String> {
   let mut found: Vec<String> = Vec::new();
   let bytes = content.as_bytes();
   let mut at = 0;
   while at < bytes.len() {
      if content[at..].starts_with("http://") || content[at..].starts_with("https://") {
         let start = at;
         while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'<' && bytes[at] != b'>' {
            at += 1;
         }
         let mut url = &content[start..at];
         while matches!(url.chars().last(), Some('.' | ',' | '!' | '?' | ';' | ':')) {
            url = &url[..url.len() - 1];
         }
         if url.len() > "https://".len() {
            found.push(url.to_owned());
         }
      } else {
         at += content[at..].chars().next().map_or(1, char::len_utf8);
      }
   }
   found
}

/// The host of `url` (lowercase, no port, no leading www.), and its path and
/// `v` query value when it has them.
fn parts(url: &str) -> Option<(String, String, Option<String>)> {
   let rest = url.split("://").nth(1)?;
   let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
   let host = rest[..host_end].split('@').next_back()?.split(':').next()?.to_ascii_lowercase();
   let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
   let path = rest[host_end..].split(['?', '#']).next().unwrap_or("").to_owned();
   let video = rest[host_end..]
      .split(['?', '&'])
      .find_map(|pair| pair.strip_prefix("v=").map(str::to_owned));
   Some((host, path, video))
}

/// Whether `url` is a rickroll by the known lists or the user's own lists.
#[must_use]
pub fn hit(url: &str, custom_links: &[String], custom_videos: &[String]) -> Option<Hit> {
   let (host, path, video) = parts(url)?;
   if custom_links.iter().any(|link| url.contains(link.as_str())) {
      return Some(Hit::Custom);
   }
   if host == "youtube.com"
      && let Some(id) = &video
   {
      if custom_videos.iter().any(|known| known == id) {
         return Some(Hit::Custom);
      }
      if KNOWN_VIDEO_IDS.contains(&id.as_str()) {
         return Some(Hit::Known);
      }
   }
   if host == "youtu.be" {
      let id = path.trim_start_matches('/');
      if custom_videos.iter().any(|known| known == id) {
         return Some(Hit::Custom);
      }
      if KNOWN_VIDEO_IDS.contains(&id) {
         return Some(Hit::Known);
      }
   }
   KNOWN_HOSTS.contains(&host.as_str()).then_some(Hit::Known)
}

/// The first rickroll link in `content`, if any, with what caught it.
#[must_use]
pub fn warning(content: &str, custom_links: &[String], custom_videos: &[String]) -> Option<Hit> {
   urls(content).iter().find_map(|url| hit(url, custom_links, custom_videos))
}

/// The line under a caught message.
#[must_use]
pub fn line(hit: Hit) -> &'static str {
   match hit {
      Hit::Known => "This link is a known rickroll.",
      Hit::Custom => "This link matches one of your own rickroll filters.",
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn known_rickrolls_hit() {
      let none: Vec<String> = Vec::new();
      assert_eq!(hit("https://www.youtube.com/watch?v=dQw4w9WgXcQ", &none, &none), Some(Hit::Known));
      assert_eq!(hit("https://youtu.be/dQw4w9WgXcQ?t=42", &none, &none), Some(Hit::Known));
      assert_eq!(hit("https://rickroll.link/x", &none, &none), Some(Hit::Known));
      assert_eq!(hit("https://www.youtube.com/watch?v=abc123XYZ-_", &none, &none), None);
      assert_eq!(hit("https://example.com/watch?v=dQw4w9WgXcQ", &none, &none), None);
   }

   #[test]
   fn custom_lists_hit_first() {
      let links = list("bad.example/x, other.com");
      let videos = list("myVideoId1");
      assert_eq!(hit("https://bad.example/x", &links, &videos), Some(Hit::Custom));
      assert_eq!(hit("https://youtu.be/myVideoId1", &links, &videos), Some(Hit::Custom));
      assert_eq!(hit("https://youtube.com/watch?v=myVideoId1", &links, &videos), Some(Hit::Custom));
      assert_eq!(hit("https://example.com/fine", &links, &videos), None);
   }

   #[test]
   fn links_come_out_of_markdown() {
      let found = urls("see [this](https://youtu.be/dQw4w9WgXcQ) and <https://example.com/a>.");
      assert!(found.iter().any(|url| url.contains("youtu.be")), "{found:?}");
      assert!(found.iter().any(|url| url == "https://example.com/a"), "{found:?}");
      let none: Vec<String> = Vec::new();
      assert_eq!(
         warning("never gonna give you up https://youtu.be/oHg5SJYRHA0", &none, &none),
         Some(Hit::Known)
      );
      assert_eq!(warning("nothing here", &none, &none), None);
   }
}
