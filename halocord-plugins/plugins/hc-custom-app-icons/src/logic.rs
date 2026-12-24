//! PNG checks, icon names and base64 for keeping icons in storage, free of the host.

/// Sunbird refuses an app icon over 1 MiB.
pub const MOST_BYTES: usize = 1024 * 1024;
/// Most icons kept in the library.
pub const MOST_ICONS: usize = 10;
/// Longest icon name.
pub const MOST_NAME: usize = 32;
/// Storage key prefix for one kept icon.
pub const PREFIX: &str = "icon:";

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
   NotPng,
   TooBig(usize),
   Empty,
}

impl Refused {
   pub fn say(&self) -> String {
      match self {
         Self::NotPng => "that is not a PNG picture".to_owned(),
         Self::TooBig(bytes) => format!("that picture is {} KiB, and the most is 1024 KiB", bytes.div_ceil(1024)),
         Self::Empty => "that picture is empty".to_owned(),
      }
   }
}

/// Checks the bytes are a PNG Sunbird will take.
pub fn check(bytes: &[u8]) -> Result<(), Refused> {
   if bytes.is_empty() {
      return Err(Refused::Empty);
   }
   if !bytes.starts_with(&PNG) {
      return Err(Refused::NotPng);
   }
   if bytes.len() > MOST_BYTES {
      return Err(Refused::TooBig(bytes.len()));
   }
   Ok(())
}

/// Only web links are fetched.
pub fn web(url: &str) -> bool {
   let url = url.trim();
   (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(char::is_whitespace)
}

/// A name safe for a storage key: lower case letters, digits, `-` and `_`, other runs become `-`.
pub fn clean_name(name: &str) -> Option<String> {
   let mut out = String::new();
   for c in name.trim().chars() {
      if c.is_ascii_alphanumeric() || c == '_' {
         out.push(c.to_ascii_lowercase());
      } else if !out.ends_with('-') && !out.is_empty() {
         out.push('-');
      }
      if out.len() >= MOST_NAME {
         break;
      }
   }
   let out = out.trim_end_matches('-').to_owned();
   (!out.is_empty()).then_some(out)
}

/// A name for a picked file: its file name without the extension.
pub fn name_from_file(filename: &str) -> Option<String> {
   let stem = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
   let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
   clean_name(stem)
}

pub fn encode(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for i in 0..4 {
         if i <= chunk.len() {
            out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
         } else {
            out.push('=');
         }
      }
   }
   out
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
   let text = text.trim().trim_end_matches('=');
   let mut out = Vec::with_capacity(text.len() * 3 / 4);
   let mut n: u32 = 0;
   let mut bits = 0;
   for c in text.bytes() {
      let v = ALPHABET.iter().position(|&a| a == c)? as u32;
      n = (n << 6) | v;
      bits += 6;
      if bits >= 8 {
         bits -= 8;
         out.push((n >> bits) as u8);
         n &= (1 << bits) - 1;
      }
   }
   Some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn png(len: usize) -> Vec<u8> {
      let mut bytes = PNG.to_vec();
      bytes.resize(len, 7);
      bytes
   }

   #[test]
   fn takes_a_small_png() {
      assert_eq!(check(&png(100)), Ok(()));
      assert_eq!(check(&png(MOST_BYTES)), Ok(()));
   }

   #[test]
   fn refuses_others() {
      assert_eq!(check(&[]), Err(Refused::Empty));
      assert_eq!(check(b"GIF89a....."), Err(Refused::NotPng));
      assert_eq!(check(&png(MOST_BYTES + 1)), Err(Refused::TooBig(MOST_BYTES + 1)));
      assert_eq!(Refused::TooBig(MOST_BYTES + 1).say(), "that picture is 1025 KiB, and the most is 1024 KiB");
   }

   #[test]
   fn only_web_links() {
      assert!(web("https://example.com/a.png"));
      assert!(web(" http://example.com/a.png "));
      assert!(!web("file:///C:/a.png"));
      assert!(!web("https://exa mple.com"));
   }

   #[test]
   fn cleans_names() {
      assert_eq!(clean_name("  My Icon!! v2 "), Some("my-icon-v2".to_owned()));
      assert_eq!(clean_name("___"), Some("___".to_owned()));
      assert_eq!(clean_name("!!!"), None);
      assert_eq!(clean_name(&"a".repeat(50)).map(|n| n.len()), Some(MOST_NAME));
      assert_eq!(name_from_file("C:\\pics\\Blue Cat.png"), Some("blue-cat".to_owned()));
      assert_eq!(name_from_file("icon"), Some("icon".to_owned()));
   }

   #[test]
   fn base64_matches_known_values() {
      assert_eq!(encode(b""), "");
      assert_eq!(encode(b"f"), "Zg==");
      assert_eq!(encode(b"fo"), "Zm8=");
      assert_eq!(encode(b"foo"), "Zm9v");
      assert_eq!(encode(b"foobar"), "Zm9vYmFy");
      assert_eq!(decode("Zm9vYmE="), Some(b"fooba".to_vec()));
      assert_eq!(decode("Zg=="), Some(b"f".to_vec()));
      assert_eq!(decode("not*base64"), None);
   }

   #[test]
   fn base64_round_trips_every_byte() {
      let bytes: Vec<u8> = (0..=255).chain((0..=255).rev()).collect();
      for len in [0, 1, 2, 3, 4, 255, 512] {
         assert_eq!(decode(&encode(&bytes[..len])), Some(bytes[..len].to_vec()));
      }
   }
}
