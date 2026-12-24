//! Finds magnet links in message text and reads the file name, size and hash out of each.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Magnet {
   /// The whole `magnet:?` link as written.
   pub link: String,
   /// The display name (`dn`), decoded.
   pub name: Option<String>,
   /// The exact size in bytes (`xl`).
   pub size: Option<u64>,
   /// The info hash from the first `xt=urn:btih:` or `xt=urn:btmh:`.
   pub hash: Option<String>,
   /// How many trackers (`tr`) the link names.
   pub trackers: usize,
}

/// Characters that end a link in chat text.
fn ends_link(c: char) -> bool {
   c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '|' | ')' | ']')
}

fn hex(b: u8) -> Option<u8> {
   match b {
      b'0'..=b'9' => Some(b - b'0'),
      b'a'..=b'f' => Some(b - b'a' + 10),
      b'A'..=b'F' => Some(b - b'A' + 10),
      _ => None,
   }
}

/// Decodes `%xx` escapes and `+` as a space, keeping bad escapes as written.
pub fn decode(text: &str) -> String {
   let bytes = text.as_bytes();
   let mut out = Vec::with_capacity(bytes.len());
   let mut at = 0;
   while at < bytes.len() {
      match bytes[at] {
         b'+' => {
            out.push(b' ');
            at += 1;
         },
         b'%' => {
            match (bytes.get(at + 1).copied().and_then(hex), bytes.get(at + 2).copied().and_then(hex)) {
               (Some(high), Some(low)) => {
                  out.push(high << 4 | low);
                  at += 3;
               },
               _ => {
                  out.push(b'%');
                  at += 1;
               },
            }
         },
         b => {
            out.push(b);
            at += 1;
         },
      }
   }
   String::from_utf8_lossy(&out).into_owned()
}

/// Reads one magnet link.
pub fn parse(link: &str) -> Option<Magnet> {
   let query = link.get(..8).filter(|head| head.eq_ignore_ascii_case("magnet:?")).map(|_| &link[8..])?;
   let mut magnet = Magnet { link: link.to_owned(), name: None, size: None, hash: None, trackers: 0 };
   for pair in query.split('&') {
      let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
      match key.to_ascii_lowercase().as_str() {
         "dn" if magnet.name.is_none() => {
            let name = decode(value).trim().to_owned();
            if !name.is_empty() {
               magnet.name = Some(name);
            }
         },
         "xl" if magnet.size.is_none() => magnet.size = value.parse().ok(),
         "tr" => magnet.trackers += 1,
         "xt" if magnet.hash.is_none() => {
            let value = decode(value);
            let lower = value.to_ascii_lowercase();
            for prefix in ["urn:btih:", "urn:btmh:"] {
               if lower.starts_with(prefix) && value.len() > prefix.len() {
                  magnet.hash = Some(value[prefix.len()..].to_owned());
               }
            }
         },
         _ => {},
      }
   }
   (magnet.hash.is_some() || magnet.name.is_some()).then_some(magnet)
}

/// Every magnet link in `text`, in order, without repeats, at most `most`.
pub fn find(text: &str, most: usize) -> Vec<Magnet> {
   let mut found: Vec<Magnet> = Vec::new();
   let lower = text.to_ascii_lowercase();
   let mut from = 0;
   while found.len() < most {
      let Some(at) = lower[from..].find("magnet:?").map(|at| at + from) else { break };
      let end = text[at..].find(ends_link).map_or(text.len(), |end| at + end);
      if let Some(magnet) = parse(&text[at..end])
         && !found.iter().any(|seen| seen.link == magnet.link)
      {
         found.push(magnet);
      }
      from = end.max(at + 8);
   }
   found
}

/// A size like `1.4 GB`, in powers of 1024 the way torrent clients show it.
pub fn size(bytes: u64) -> String {
   const UNITS: [&str; 6] = ["bytes", "KB", "MB", "GB", "TB", "PB"];
   if bytes < 1024 {
      return format!("{bytes} bytes");
   }
   #[expect(clippy::cast_precision_loss, reason = "shown to one decimal")]
   let mut value = bytes as f64;
   let mut unit = 0;
   while value >= 1024.0 && unit < UNITS.len() - 1 {
      value /= 1024.0;
      unit += 1;
   }
   format!("{value:.1} {}", UNITS[unit])
}

/// The line shown for one link.
pub fn label(magnet: &Magnet, show_size: bool, show_hash: bool) -> String {
   let mut text = match (&magnet.name, &magnet.hash) {
      (Some(name), _) => format!("Magnet: {name}"),
      (None, Some(hash)) => format!("Magnet {}", short(hash)),
      (None, None) => "Magnet link".to_owned(),
   };
   if show_size && let Some(bytes) = magnet.size {
      text.push_str(&format!(" ({})", size(bytes)));
   }
   if show_hash && magnet.name.is_some() && let Some(hash) = &magnet.hash {
      text.push_str(&format!(" {}", short(hash)));
   }
   text
}

fn short(hash: &str) -> String {
   hash.chars().take(8).collect::<String>().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
   use super::*;

   const UBUNTU: &str = "magnet:?xt=urn:btih:3B245504CF5F11BBDBE1201CEA6A6BF45AEE1BC0&dn=ubuntu-24.04-desktop-amd64.iso&xl=6114656256&tr=https%3A%2F%2Ftorrent.ubuntu.com%2Fannounce&tr=udp%3A%2F%2Fexample.org%3A80";

   #[test]
   fn reads_name_size_hash_and_trackers() {
      let magnet = parse(UBUNTU).unwrap();
      assert_eq!(magnet.name.as_deref(), Some("ubuntu-24.04-desktop-amd64.iso"));
      assert_eq!(magnet.size, Some(6_114_656_256));
      assert_eq!(magnet.hash.as_deref(), Some("3B245504CF5F11BBDBE1201CEA6A6BF45AEE1BC0"));
      assert_eq!(magnet.trackers, 2);
   }

   #[test]
   fn decodes_names() {
      assert_eq!(decode("My+Film%20%282024%29"), "My Film (2024)");
      assert_eq!(decode("100%"), "100%");
      assert_eq!(decode("%zz"), "%zz");
      assert_eq!(decode("caf%C3%A9"), "café");
   }

   #[test]
   fn finds_links_in_chat_text() {
      let text = format!("grab <{UBUNTU}> or ||magnet:?xt=urn:btih:abcdef0123&dn=two|| and {UBUNTU} again");
      let found = find(&text, 10);
      assert_eq!(found.len(), 2);
      assert_eq!(found[1].name.as_deref(), Some("two"));
      assert_eq!(find(&text, 1).len(), 1);
      assert!(find("magnet:? nothing here", 10).is_empty());
      assert!(find("no links", 10).is_empty());
      assert_eq!(find("MAGNET:?xt=urn:btih:ABC", 10).len(), 1);
   }

   #[test]
   fn sizes_and_labels() {
      assert_eq!(size(512), "512 bytes");
      assert_eq!(size(1536), "1.5 KB");
      assert_eq!(size(6_114_656_256), "5.7 GB");
      let magnet = parse(UBUNTU).unwrap();
      assert_eq!(label(&magnet, true, false), "Magnet: ubuntu-24.04-desktop-amd64.iso (5.7 GB)");
      assert_eq!(label(&magnet, false, true), "Magnet: ubuntu-24.04-desktop-amd64.iso 3b245504");
      let bare = parse("magnet:?xt=urn:btih:ABCDEF0123456789").unwrap();
      assert_eq!(label(&bare, true, true), "Magnet abcdef01");
   }
}
