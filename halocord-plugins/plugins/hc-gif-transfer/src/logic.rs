//! Reading and writing the favourite GIF list in Discord's settings.
//!
//! `GET /users/@me/settings-proto/2` answers `{"settings": "<base64>"}`, a
//! `FrecencyUserSettings` protobuf. Field 2 is `FavoriteGIFs`, whose field 1 is
//! `map<string, FavoriteGIF>`: each entry has the URL as key (1) and the GIF as value (2).
//! A GIF holds its format (1), media URL (2), width (3), height (4) and saved order (5).
//! A `PATCH` with only field 2 merges into the saved settings, so the rest stays as it is.

/// One favourite GIF.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gif {
   pub url:    String,
   pub src:    String,
   pub width:  u32,
   pub height: u32,
   pub format: u32,
   pub order:  u32,
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `text` decoded from standard or URL-safe base64.
#[must_use]
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
   let mut out = Vec::with_capacity(text.len() * 3 / 4);
   let mut buffer = 0u32;
   let mut bits = 0;
   for byte in text.bytes() {
      let value = match byte {
         b'A'..=b'Z' => byte - b'A',
         b'a'..=b'z' => byte - b'a' + 26,
         b'0'..=b'9' => byte - b'0' + 52,
         b'+' | b'-' => 62,
         b'/' | b'_' => 63,
         b'=' => break,
         b'\r' | b'\n' | b' ' => continue,
         _ => return None,
      };
      buffer = (buffer << 6) | u32::from(value);
      bits += 6;
      if bits >= 8 {
         bits -= 8;
         out.push((buffer >> bits) as u8);
         buffer &= (1 << bits) - 1;
      }
   }
   Some(out)
}

/// The GIFs of `wanted` that are not in `have`.
#[must_use]
pub fn missing(have: &[Gif], wanted: &[Gif]) -> Vec<Gif> {
   let known: std::collections::HashSet<&str> = have.iter().map(|gif| gif.url.as_str()).collect();
   wanted.iter().filter(|gif| !known.contains(gif.url.as_str())).cloned().collect()
}

/// Whether Discord's answer is a rate limit, like TestCord's check (429, or a `retry_after`).
#[must_use]
pub fn rate_limited(status: u16, body: &str) -> bool {
   status == 429 || body.contains("retry_after") || body.contains("rate limit")
}

/// What Verify reports: how many of a file's GIFs are saved, the missing links and the repeats.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
   pub found:      usize,
   pub missing:    Vec<String>,
   pub duplicates: usize,
}

/// Compares an export file's GIFs with the saved ones, counting each line of the file.
#[must_use]
pub fn verify(have: &[Gif], file: &[Gif]) -> Report {
   let known: std::collections::HashSet<&str> = have.iter().map(|gif| gif.url.as_str()).collect();
   let mut seen = std::collections::HashSet::new();
   let mut report = Report::default();
   for gif in file {
      if known.contains(gif.url.as_str()) {
         report.found += 1;
      } else {
         report.missing.push(gif.url.clone());
      }
      if !seen.insert(gif.url.as_str()) {
         report.duplicates += 1;
      }
   }
   report
}

/// `bytes` as standard, padded base64.
#[must_use]
pub fn to_base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         if index <= chunk.len() {
            out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

enum Field<'a> {
   Varint(u64),
   Bytes(&'a [u8]),
   Other,
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
   let mut value = 0u64;
   for shift in (0..64).step_by(7) {
      let byte = *bytes.get(*at)?;
      *at += 1;
      value |= u64::from(byte & 0x7F) << shift;
      if byte & 0x80 == 0 {
         return Some(value);
      }
   }
   None
}

fn fields(bytes: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
   let mut out = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let key = varint(bytes, &mut at)?;
      let field = match key & 7 {
         0 => Field::Varint(varint(bytes, &mut at)?),
         1 => {
            at = at.checked_add(8)?;
            Field::Other
         },
         2 => {
            let length = usize::try_from(varint(bytes, &mut at)?).ok()?;
            let end = at.checked_add(length)?;
            let slice = bytes.get(at..end)?;
            at = end;
            Field::Bytes(slice)
         },
         5 => {
            at = at.checked_add(4)?;
            Field::Other
         },
         _ => return None,
      };
      if at > bytes.len() {
         return None;
      }
      out.push((key >> 3, field));
   }
   Some(out)
}

fn small(value: u64) -> u32 {
   u32::try_from(value).unwrap_or(u32::MAX)
}

fn gif(url: String, value: &[u8]) -> Option<Gif> {
   let mut out = Gif {
      url,
      ..Gif::default()
   };
   for (number, field) in fields(value)? {
      match (number, field) {
         (1, Field::Varint(format)) => out.format = small(format),
         (2, Field::Bytes(src)) => out.src = String::from_utf8(src.to_vec()).ok()?,
         (3, Field::Varint(width)) => out.width = small(width),
         (4, Field::Varint(height)) => out.height = small(height),
         (5, Field::Varint(order)) => out.order = small(order),
         _ => {},
      }
   }
   Some(out)
}

/// The favourite GIFs in a `FrecencyUserSettings` message, by saved order.
#[must_use]
pub fn decode(settings: &[u8]) -> Option<Vec<Gif>> {
   let mut gifs = Vec::new();
   for (number, field) in fields(settings)? {
      let (2, Field::Bytes(favorites)) = (number, field) else {
         continue;
      };
      for (number, field) in fields(favorites)? {
         let (1, Field::Bytes(entry)) = (number, field) else {
            continue;
         };
         let mut url = None;
         let mut value: &[u8] = &[];
         for (number, field) in fields(entry)? {
            match (number, field) {
               (1, Field::Bytes(key)) => url = String::from_utf8(key.to_vec()).ok(),
               (2, Field::Bytes(bytes)) => value = bytes,
               _ => {},
            }
         }
         if let Some(url) = url.filter(|url| !url.is_empty()) {
            gifs.push(gif(url, value)?);
         }
      }
   }
   gifs.sort_by_key(|gif| gif.order);
   Some(gifs)
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
   loop {
      let byte = (value & 0x7F) as u8;
      value >>= 7;
      if value == 0 {
         out.push(byte);
         return;
      }
      out.push(byte | 0x80);
   }
}

fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
   put_varint(out, number << 3 | 2);
   put_varint(out, bytes.len() as u64);
   out.extend_from_slice(bytes);
}

fn put_number(out: &mut Vec<u8>, number: u64, value: u32) {
   if value != 0 {
      put_varint(out, number << 3);
      put_varint(out, u64::from(value));
   }
}

/// A `FrecencyUserSettings` message holding only these favourite GIFs.
#[must_use]
pub fn encode(gifs: &[Gif]) -> Vec<u8> {
   let mut map = Vec::new();
   for gif in gifs {
      let mut value = Vec::new();
      put_number(&mut value, 1, gif.format);
      if !gif.src.is_empty() {
         put_bytes(&mut value, 2, gif.src.as_bytes());
      }
      put_number(&mut value, 3, gif.width);
      put_number(&mut value, 4, gif.height);
      put_number(&mut value, 5, gif.order);
      let mut entry = Vec::new();
      put_bytes(&mut entry, 1, gif.url.as_bytes());
      put_bytes(&mut entry, 2, &value);
      put_bytes(&mut map, 1, &entry);
   }
   let mut out = Vec::new();
   put_bytes(&mut out, 2, &map);
   out
}

/// What an import adds: the GIFs from `file` the account lacks (all of them when
/// `skip_saved` is off), each given an order after the newest saved one.
#[must_use]
pub fn additions(saved: &[Gif], file: &[Gif], skip_saved: bool) -> Vec<Gif> {
   let mut next = saved.iter().map(|gif| gif.order).max().unwrap_or(0);
   let mut seen: Vec<&str> = if skip_saved { saved.iter().map(|gif| gif.url.as_str()).collect() } else { Vec::new() };
   let mut ordered: Vec<&Gif> = file.iter().filter(|gif| !gif.url.is_empty()).collect();
   ordered.sort_by_key(|gif| gif.order);
   let mut out = Vec::new();
   for gif in ordered {
      if seen.contains(&gif.url.as_str()) {
         continue;
      }
      seen.push(&gif.url);
      next = next.saturating_add(1);
      out.push(Gif {
         order: next,
         ..gif.clone()
      });
   }
   out
}

/// A file name for an export made at `stamp` (any text without slashes).
#[must_use]
pub fn file_name(stamp: &str) -> String {
   let clean: String = stamp.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect();
   format!("gif-favorites-{clean}.json")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn sample(url: &str, order: u32) -> Gif {
      Gif {
         url: url.to_owned(),
         src: format!("{url}.mp4"),
         width: 498,
         height: 280,
         format: 2,
         order,
      }
   }

   #[test]
   fn finds_the_gifs_that_did_not_stick() {
      let have = [sample("a", 1)];
      assert_eq!(missing(&have, &[sample("a", 9), sample("b", 2)]), [sample("b", 2)]);
   }

   #[test]
   fn base64_round_trips() {
      for text in ["", "a", "ab", "abc", "abcd", "hello world"] {
         let encoded = to_base64(text.as_bytes());
         assert_eq!(from_base64(&encoded).unwrap(), text.as_bytes());
      }
      assert_eq!(to_base64(b"abc"), "YWJj");
      assert_eq!(to_base64(b"ab"), "YWI=");
      assert_eq!(to_base64(b"a"), "YQ==");
   }

   #[test]
   fn protobuf_round_trips() {
      let gifs = vec![sample("https://tenor.com/a", 1), sample("https://tenor.com/b", 2)];
      assert_eq!(decode(&encode(&gifs)).unwrap(), gifs);
   }

   #[test]
   fn decode_skips_other_fields() {
      let mut bytes = vec![0x0A, 0x02, 0x08, 0x01];
      bytes.extend(encode(&[sample("https://x/1", 3)]));
      bytes.extend([0x18, 0x05]);
      assert_eq!(decode(&bytes).unwrap(), vec![sample("https://x/1", 3)]);
   }

   #[test]
   fn decode_refuses_cut_messages() {
      let bytes = encode(&[sample("https://x/1", 1)]);
      assert!(decode(&bytes[..bytes.len() - 2]).is_none());
   }

   #[test]
   fn additions_skip_saved_and_follow_on() {
      let saved = vec![sample("a", 4), sample("b", 9)];
      let file = vec![sample("c", 2), sample("a", 1), sample("d", 1), sample("c", 5)];
      let added = additions(&saved, &file, true);
      let urls: Vec<&str> = added.iter().map(|gif| gif.url.as_str()).collect();
      assert_eq!(urls, ["d", "c"]);
      assert_eq!(added.iter().map(|gif| gif.order).collect::<Vec<_>>(), [10, 11]);
      assert_eq!(additions(&saved, &file, false).len(), 3);
   }

   #[test]
   fn spots_rate_limits() {
      assert!(rate_limited(429, ""));
      assert!(rate_limited(400, "{\"retry_after\": 1.5}"));
      assert!(!rate_limited(400, "{\"code\": 50035}"));
      assert!(!rate_limited(200, ""));
   }

   #[test]
   fn verifies_a_file() {
      let gif = |url: &str| Gif { url: url.to_owned(), ..Gif::default() };
      let have = [gif("a"), gif("b")];
      let file = [gif("a"), gif("c"), gif("c"), gif("b")];
      let report = verify(&have, &file);
      assert_eq!(report.found, 2);
      assert_eq!(report.missing, vec!["c".to_owned(), "c".to_owned()]);
      assert_eq!(report.duplicates, 1);
   }

   #[test]
   fn names_files() {
      assert_eq!(file_name("2026-12-11T10:00"), "gif-favorites-2026-12-11T10-00.json");
   }
}
