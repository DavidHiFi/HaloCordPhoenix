//! Reads the favourite GIF list out of Discord's settings.
//!
//! `GET /users/@me/settings-proto/2` answers `{"settings": "<base64>"}`, a
//! `FrecencyUserSettings` protobuf. Field 2 is `FavoriteGIFs`, whose field 1 is
//! `map<string, FavoriteGIF>`: each entry has the URL as key (1) and the GIF as value (2),
//! and a GIF's field 5 is the order it was saved in.

pub fn base64(text: &str) -> Option<Vec<u8>> {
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

/// One field of a protobuf message.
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

/// Every field of `bytes`, or None when the message is cut short.
fn fields(bytes: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
   let mut out = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let key = varint(bytes, &mut at)?;
      let number = key >> 3;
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
      out.push((number, field));
   }
   Some(out)
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Gif {
   pub url:   String,
   pub order: u64,
}

/// The favourite GIFs in the order Discord stores them.
pub fn favorites(settings: &[u8]) -> Option<Vec<Gif>> {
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
         let mut order = 0;
         for (number, field) in fields(entry)? {
            match (number, field) {
               (1, Field::Bytes(key)) => url = String::from_utf8(key.to_vec()).ok(),
               (2, Field::Bytes(value)) => {
                  for (number, field) in fields(value)? {
                     if let (5, Field::Varint(saved)) = (number, field) {
                        order = saved;
                     }
                  }
               },
               _ => {},
            }
         }
         if let Some(url) = url.filter(|url| !url.is_empty()) {
            gifs.push(Gif { url, order });
         }
      }
   }
   Some(gifs)
}

/// Newest saved first when asked, else as Discord keeps them.
pub fn ordered(mut gifs: Vec<Gif>, newest_first: bool) -> Vec<Gif> {
   if newest_first {
      gifs.sort_by_key(|g| std::cmp::Reverse(g.order));
   }
   gifs
}

/// One URL per line.
pub fn listing(gifs: &[Gif]) -> String {
   gifs.iter().map(|gif| gif.url.as_str()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn bytes(field: u8, data: &[u8]) -> Vec<u8> {
      let mut out = vec![(field << 3) | 2, data.len() as u8];
      out.extend_from_slice(data);
      out
   }

   fn gif(url: &str, order: u8) -> Vec<u8> {
      let mut value = vec![1 << 3, 1];
      value.extend([5 << 3, order]);
      let mut entry = bytes(1, url.as_bytes());
      entry.extend(bytes(2, &value));
      bytes(1, &entry)
   }

   fn settings() -> Vec<u8> {
      let mut favorites = gif("https://a.gif", 1);
      favorites.extend(gif("https://b.gif", 2));
      favorites.extend([2 << 3, 1]);
      let mut out = bytes(1, &[1 << 3, 7]);
      out.extend(bytes(2, &favorites));
      out.extend(bytes(3, b"stickers"));
      out
   }

   #[test]
   fn decodes_base64() {
      assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
      assert_eq!(base64("aGk").unwrap(), b"hi");
      assert_eq!(base64("a?b"), None);
   }

   #[test]
   fn reads_favorites() {
      let gifs = favorites(&settings()).unwrap();
      assert_eq!(gifs, vec![
         Gif { url: "https://a.gif".into(), order: 1 },
         Gif { url: "https://b.gif".into(), order: 2 },
      ]);
      assert_eq!(listing(&gifs), "https://a.gif\nhttps://b.gif");
      let newest = ordered(gifs, true);
      assert_eq!(newest[0].url, "https://b.gif");
   }

   #[test]
   fn empty_and_broken() {
      assert_eq!(favorites(&[]).unwrap(), vec![]);
      assert_eq!(favorites(&[(2 << 3) | 2, 50, 1]), None);
   }
}
