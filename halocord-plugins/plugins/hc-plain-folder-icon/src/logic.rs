//! Reads the server folders out of Discord's settings blob and builds each
//! folder's picture link. Std only, so it tests on the host.

/// The most folders one account is read for, so a broken blob stays small.
pub const MAX_FOLDERS: usize = 500;

/// One server folder: its id, and its colour as `0xRRGGBB` when it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Folder {
   pub id:    u64,
   pub color: Option<u32>,
}

/// One protobuf field: its number and value.
enum Field<'a> {
   Varint(u64),
   Bytes(&'a [u8]),
   Fixed,
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
   let mut value = 0_u64;
   for shift in (0..64).step_by(7) {
      let byte = *bytes.get(*at)?;
      *at += 1;
      value |= u64::from(byte & 0x7f) << shift;
      if byte < 0x80 {
         return Some(value);
      }
   }
   None
}

/// Every field of the message in `bytes`, stopping at the first broken one.
fn fields(bytes: &[u8]) -> Vec<(u64, Field<'_>)> {
   let mut out = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let Some(key) = varint(bytes, &mut at) else { break };
      let field = match key & 7 {
         0 => {
            let Some(value) = varint(bytes, &mut at) else { break };
            Field::Varint(value)
         },
         1 => {
            at += 8;
            Field::Fixed
         },
         5 => {
            at += 4;
            Field::Fixed
         },
         2 => {
            let Some(len) = varint(bytes, &mut at) else { break };
            let Ok(len) = usize::try_from(len) else { break };
            let Some(value) = bytes.get(at..at.saturating_add(len)) else { break };
            at += len;
            Field::Bytes(value)
         },
         _ => break,
      };
      if at > bytes.len() {
         break;
      }
      out.push((key >> 3, field));
   }
   out
}

/// The number inside a wrapper message like `Int64Value`.
fn wrapped(bytes: &[u8]) -> Option<u64> {
   fields(bytes).into_iter().find_map(|(number, field)| {
      match (number, field) {
         (1, Field::Varint(value)) => Some(value),
         _ => None,
      }
   })
}

/// The folders in a `PreloadedUserSettings` blob, or `None` when it has no
/// folder list at all (a partial update about something else).
#[must_use]
pub fn folders(settings: &[u8]) -> Option<Vec<Folder>> {
   let list = fields(settings).into_iter().find_map(|(number, field)| {
      match (number, field) {
         (14, Field::Bytes(list)) => Some(list),
         _ => None,
      }
   })?;
   let mut out = Vec::new();
   for (number, field) in fields(list) {
      let (1, Field::Bytes(folder)) = (number, field) else { continue };
      let mut id = None;
      let mut color = None;
      let mut servers = 0_usize;
      for (number, field) in fields(folder) {
         match (number, field) {
            // The server ids arrive one fixed64 field each, or packed into a
            // single bytes field. A folder with none has an empty tile, and
            // drawing a picture on that tile crashes the client.
            (1, Field::Fixed) => servers += 1,
            (1, Field::Bytes(packed)) => servers += packed.len() / 8,
            (2, Field::Bytes(value)) => id = wrapped(value),
            (4, Field::Bytes(value)) => {
               color = wrapped(value).and_then(|value| u32::try_from(value & 0xff_ff_ff).ok());
            },
            _ => {},
         }
      }
      // A server outside any folder sits in the list with no id, so it and
      // every folder with no servers are skipped.
      if servers == 0 {
         continue;
      }
      if let Some(id) = id.filter(|&id| id != 0) {
         out.push(Folder { id, color });
      }
      if out.len() >= MAX_FOLDERS {
         break;
      }
   }
   Some(out)
}

/// `text` read as hex, as SQLite's `hex()` writes a blob.
#[must_use]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
   let text = text.trim().as_bytes();
   if !text.len().is_multiple_of(2) {
      return None;
   }
   let digit = |byte: u8| (byte as char).to_digit(16);
   text
      .chunks(2)
      .map(|pair| u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok())
      .collect()
}

/// `text` read as standard base64, as the gateway sends the settings blob.
#[must_use]
pub fn base64(text: &str) -> Option<Vec<u8>> {
   let mut out = Vec::with_capacity(text.len() / 4 * 3);
   let mut buffer = 0_u32;
   let mut bits = 0;
   for byte in text.trim().bytes() {
      let value = match byte {
         b'A'..=b'Z' => byte - b'A',
         b'a'..=b'z' => byte - b'a' + 26,
         b'0'..=b'9' => byte - b'0' + 52,
         b'+' | b'-' => 62,
         b'/' | b'_' => 63,
         b'=' => break,
         b'\r' | b'\n' => continue,
         _ => return None,
      };
      buffer = (buffer << 6) | u32::from(value);
      bits += 6;
      if bits >= 8 {
         bits -= 8;
         out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
      }
   }
   Some(out)
}

/// A colour typed as `#5865f2`, `5865F2` or `0x5865f2`.
#[must_use]
pub fn hex_color(text: &str) -> Option<u32> {
   let text = text.trim();
   let text = text.strip_prefix('#').or_else(|| text.strip_prefix("0x")).unwrap_or(text);
   if text.len() != 6 {
      return None;
   }
   u32::from_str_radix(text, 16).ok()
}

/// The picture link for a folder: `template` with `{color}` swapped for the
/// folder's colour as six hex digits, or `fallback` where it has none.
#[must_use]
pub fn picture(template: &str, color: Option<u32>, fallback: u32) -> String {
   let color = format!("{:06x}", color.unwrap_or(fallback) & 0xff_ff_ff);
   template.trim().replace("{color}", &color)
}

/// Whether `url` is a web link the folder picture call takes.
#[must_use]
pub fn web_link(url: &str) -> bool {
   let lower = url.trim().to_ascii_lowercase();
   lower.starts_with("https://") || lower.starts_with("http://")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn varint_bytes(mut value: u64) -> Vec<u8> {
      let mut out = Vec::new();
      loop {
         let byte = u8::try_from(value & 0x7f).unwrap();
         value >>= 7;
         if value == 0 {
            out.push(byte);
            return out;
         }
         out.push(byte | 0x80);
      }
   }

   fn bytes_field(number: u64, value: &[u8]) -> Vec<u8> {
      let mut out = varint_bytes(number << 3 | 2);
      out.extend(varint_bytes(value.len() as u64));
      out.extend_from_slice(value);
      out
   }

   fn wrapper(value: u64) -> Vec<u8> {
      let mut out = varint_bytes(1 << 3);
      out.extend(varint_bytes(value));
      out
   }

   fn folder(id: Option<u64>, color: Option<u64>, servers: &[u64]) -> Vec<u8> {
      let mut out = Vec::new();
      for server in servers {
         out.extend(varint_bytes(1 << 3 | 1));
         out.extend(server.to_le_bytes());
      }
      if let Some(id) = id {
         out.extend(bytes_field(2, &wrapper(id)));
      }
      out.extend(bytes_field(3, b"\n\x04Name"));
      if let Some(color) = color {
         out.extend(bytes_field(4, &wrapper(color)));
      }
      out
   }

   fn settings(folders: &[Vec<u8>]) -> Vec<u8> {
      let mut list = Vec::new();
      for one in folders {
         list.extend(bytes_field(1, one));
      }
      let mut out = bytes_field(1, b"\x08\x01");
      out.extend(bytes_field(14, &list));
      out.extend(bytes_field(16, b"other"));
      out
   }

   #[test]
   fn reads_folders_with_ids_and_colours() {
      let blob = settings(&[
         folder(Some(111), Some(0x58_65_f2), &[1, 2, 3]),
         folder(None, None, &[4]),
         folder(Some(222), None, &[5, 6]),
      ]);
      assert_eq!(
         folders(&blob),
         Some(vec![Folder { id: 111, color: Some(0x58_65_f2) }, Folder { id: 222, color: None }])
      );
   }

   #[test]
   fn folders_without_servers_are_dropped() {
      let blob = settings(&[folder(Some(111), Some(0x58_65_f2), &[]), folder(Some(222), None, &[1, 2])]);
      assert_eq!(folders(&blob), Some(vec![Folder { id: 222, color: None }]));
   }

   #[test]
   fn packed_servers_count() {
      let mut packed = Vec::new();
      packed.extend_from_slice(&7u64.to_le_bytes());
      packed.extend_from_slice(&8u64.to_le_bytes());
      let mut entry = Vec::new();
      entry.extend(bytes_field(1, &packed));
      entry.extend(bytes_field(2, &wrapper(333)));
      let blob = settings(&[entry, folder(Some(444), None, &[])]);
      assert_eq!(folders(&blob), Some(vec![Folder { id: 333, color: None }]));
   }

   #[test]
   fn no_folder_list_is_none() {
      assert_eq!(folders(&bytes_field(16, b"x")), None);
      assert_eq!(folders(&[]), None);
   }

   #[test]
   fn broken_blob_does_not_panic() {
      let mut blob = settings(&[folder(Some(9), None, &[1])]);
      blob.truncate(blob.len() - 3);
      let _ = folders(&blob);
      assert_eq!(folders(&[0xff, 0xff, 0xff]), None);
   }

   #[test]
   fn hex_and_base64_round_trip() {
      assert_eq!(unhex("0A0bff"), Some(vec![0x0a, 0x0b, 0xff]));
      assert_eq!(unhex("abc"), None);
      assert_eq!(unhex("zz"), None);
      assert_eq!(base64("aGVsbG8="), Some(b"hello".to_vec()));
      assert_eq!(base64("aGVsbG8"), Some(b"hello".to_vec()));
      assert_eq!(base64("a$b"), None);
   }

   #[test]
   fn picture_fills_the_colour() {
      assert_eq!(picture("https://x/{color}.png", Some(0xff), 0), "https://x/0000ff.png");
      assert_eq!(picture("https://x/{color}.png", None, 0x58_65_f2), "https://x/5865f2.png");
      assert_eq!(picture(" https://x/a.png ", None, 0), "https://x/a.png");
   }

   #[test]
   fn colours_parse() {
      assert_eq!(hex_color("#5865F2"), Some(0x58_65_f2));
      assert_eq!(hex_color("0x000000"), Some(0));
      assert_eq!(hex_color("blue"), None);
   }

   #[test]
   fn only_web_links() {
      assert!(web_link("https://cdn.example/a.png"));
      assert!(!web_link("data:image/png;base64,AAAA"));
      assert!(!web_link(""));
   }
}
