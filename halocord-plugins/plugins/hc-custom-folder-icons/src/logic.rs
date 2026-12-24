//! Custom Folder Icons: which picture each server folder gets, and where the folders are.

use std::collections::BTreeMap;

/// Folders with a picture; past this, new ones are refused so the list stays small.
pub const MOST_ICONS: usize = 200;
/// Servers remembered with their folder.
pub const MOST_SERVERS: usize = 1000;
/// The original's size slider runs from 25 to 200 percent and starts at 100.
pub const SIZES: (u32, u32, u32) = (25, 200, 100);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
   pub url:  String,
   pub size: u32,
}

/// A web picture address, the only kind the host draws on a folder.
pub fn web_url(text: &str) -> Option<String> {
   let text = text.trim();
   let lower = text.to_ascii_lowercase();
   let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
      && text.len() > 8
      && !text.chars().any(|c| c.is_whitespace() || c.is_control());
   ok.then(|| text.to_owned())
}

pub fn clamp_size(size: u32) -> u32 {
   size.clamp(SIZES.0, SIZES.1)
}

/// Lines typed in the settings: `folder id = picture address`, `#` for notes.
pub fn parse_lines(text: &str) -> BTreeMap<u64, Icon> {
   let mut out = BTreeMap::new();
   for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
      let Some((id, url)) = line.split_once('=').or_else(|| line.split_once(char::is_whitespace)) else { continue };
      let (Ok(id), Some(url)) = (id.trim().parse::<u64>(), web_url(url)) else { continue };
      if out.len() < MOST_ICONS || out.contains_key(&id) {
         out.insert(id, Icon { url, size: SIZES.2 });
      }
   }
   out
}

fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The saved pictures as stored: `{"id":{"url":"...","size":100}}`.
pub fn encode(icons: &BTreeMap<u64, Icon>) -> String {
   let body = icons
      .iter()
      .map(|(id, icon)| format!(r#""{id}":{{"url":{},"size":{}}}"#, quote(&icon.url), icon.size))
      .collect::<Vec<_>>()
      .join(",");
   format!("{{{body}}}")
}

fn base64(text: &str) -> Option<Vec<u8>> {
   let value = |c: u8| match c {
      b'A'..=b'Z' => Some(c - b'A'),
      b'a'..=b'z' => Some(c - b'a' + 26),
      b'0'..=b'9' => Some(c - b'0' + 52),
      b'+' | b'-' => Some(62),
      b'/' | b'_' => Some(63),
      _ => None,
   };
   let mut out = Vec::with_capacity(text.len() * 3 / 4);
   let (mut bits, mut held) = (0u32, 0u8);
   for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
      bits = (bits << 6) | u32::from(value(c)?);
      held += 6;
      if held >= 8 {
         held -= 8;
         out.push((bits >> held) as u8);
      }
   }
   Some(out)
}

/// Reads protobuf fields: number, wire type, and the varint or the bytes.
struct Reader<'a> {
   data: &'a [u8],
   at:   usize,
}

enum Field<'a> {
   Varint(u64),
   Bytes(&'a [u8]),
   Fixed64(u64),
   Fixed32,
}

impl<'a> Reader<'a> {
   fn varint(&mut self) -> Option<u64> {
      let mut value = 0u64;
      for shift in (0..64).step_by(7) {
         let byte = *self.data.get(self.at)?;
         self.at += 1;
         value |= u64::from(byte & 0x7f) << shift;
         if byte & 0x80 == 0 {
            return Some(value);
         }
      }
      None
   }

   fn next(&mut self) -> Option<(u64, Field<'a>)> {
      if self.at >= self.data.len() {
         return None;
      }
      let key = self.varint()?;
      let field = match key & 7 {
         0 => Field::Varint(self.varint()?),
         1 => {
            let bytes = self.data.get(self.at..self.at + 8)?;
            self.at += 8;
            Field::Fixed64(u64::from_le_bytes(bytes.try_into().ok()?))
         },
         2 => {
            let len = usize::try_from(self.varint()?).ok()?;
            let bytes = self.data.get(self.at..self.at.checked_add(len)?)?;
            self.at += len;
            Field::Bytes(bytes)
         },
         5 => {
            self.data.get(self.at..self.at + 4)?;
            self.at += 4;
            Field::Fixed32
         },
         _ => return None,
      };
      Some((key >> 3, field))
   }
}

/// The `value` inside a wrapper message like `Int64Value`.
fn wrapped(bytes: &[u8]) -> Option<u64> {
   let mut reader = Reader { data: bytes, at: 0 };
   while let Some((number, field)) = reader.next() {
      if let (1, Field::Varint(value)) = (number, field) {
         return Some(value);
      }
   }
   None
}

/// Which folder each server sits in, read from the base64 `PreloadedUserSettings` Discord sends:
/// field 14 is the folder list, each folder holds its servers (1) and its id (2). `None` when the
/// settings carry no folder list, as a partial update that changed something else does.
pub fn folders(proto: &str) -> Option<BTreeMap<u64, u64>> {
   let mut out = None;
   let data = base64(proto)?;
   let mut top = Reader { data: &data, at: 0 };
   while let Some((number, field)) = top.next() {
      let (14, Field::Bytes(list)) = (number, field) else { continue };
      let out = out.get_or_insert_with(BTreeMap::new);
      let mut list = Reader { data: list, at: 0 };
      while let Some((number, field)) = list.next() {
         let (1, Field::Bytes(folder)) = (number, field) else { continue };
         let mut folder = Reader { data: folder, at: 0 };
         let (mut id, mut servers) = (None, Vec::new());
         while let Some((number, field)) = folder.next() {
            match (number, field) {
               (1, Field::Bytes(packed)) => {
                  servers.extend(packed.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)));
               },
               (1, Field::Fixed64(server)) => servers.push(server),
               (2, Field::Bytes(wrapper)) => id = wrapped(wrapper),
               _ => {},
            }
         }
         // A server outside any folder sits in a "folder" with no id.
         if let Some(id) = id.filter(|id| *id != 0) {
            for server in servers {
               if out.len() < MOST_SERVERS {
                  out.insert(server, id);
               }
            }
         }
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn varint(mut v: u64, out: &mut Vec<u8>) {
      loop {
         let byte = (v & 0x7f) as u8;
         v >>= 7;
         if v == 0 {
            out.push(byte);
            return;
         }
         out.push(byte | 0x80);
      }
   }

   fn bytes(number: u64, body: &[u8], out: &mut Vec<u8>) {
      varint(number << 3 | 2, out);
      varint(body.len() as u64, out);
      out.extend_from_slice(body);
   }

   fn encode64(data: &[u8]) -> String {
      const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
      let mut out = String::new();
      for chunk in data.chunks(3) {
         let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
         for i in 0..=chunk.len() {
            out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
         }
      }
      out
   }

   #[test]
   fn reads_folders_from_the_settings_proto() {
      let mut folder = Vec::new();
      let mut packed = Vec::new();
      packed.extend_from_slice(&11u64.to_le_bytes());
      packed.extend_from_slice(&12u64.to_le_bytes());
      bytes(1, &packed, &mut folder);
      let mut id = Vec::new();
      varint(1 << 3, &mut id);
      varint(777, &mut id);
      bytes(2, &id, &mut folder);
      let mut loose = Vec::new();
      bytes(1, &13u64.to_le_bytes(), &mut loose);
      let mut list = Vec::new();
      bytes(1, &folder, &mut list);
      bytes(1, &loose, &mut list);
      let mut top = Vec::new();
      bytes(13, b"theme", &mut top);
      bytes(14, &list, &mut top);
      let found = folders(&encode64(&top)).unwrap();
      assert_eq!(found.get(&11), Some(&777));
      assert_eq!(found.get(&12), Some(&777));
      assert_eq!(found.get(&13), None);
      assert_eq!(folders("not base64 !!"), None);
      let mut other = Vec::new();
      bytes(13, b"theme", &mut other);
      assert_eq!(folders(&encode64(&other)), None);
   }

   #[test]
   fn reads_typed_lines_and_urls() {
      let icons = parse_lines("# mine\n55 = https://example.com/a.png\nbad = https://x.y/z.png\n56 ftp://no\n57 https://example.com/b.webp");
      assert_eq!(icons.len(), 2);
      assert_eq!(icons[&55].url, "https://example.com/a.png");
      assert_eq!(icons[&57].size, 100);
      assert_eq!(web_url(" http://a.b/c "), Some("http://a.b/c".into()));
      assert_eq!(web_url("https://a b"), None);
      assert_eq!((clamp_size(5), clamp_size(500), clamp_size(80)), (25, 200, 80));
   }

   #[test]
   fn stores_and_caps() {
      let mut icons = BTreeMap::new();
      icons.insert(5, Icon { url: "https://a.b/\"q\".png".into(), size: 120 });
      assert_eq!(encode(&icons), r#"{"5":{"url":"https://a.b/\"q\".png","size":120}}"#);
      let many: String = (0..300).map(|i| format!("{i} = https://a.b/{i}.png\n")).collect();
      assert_eq!(parse_lines(&many).len(), MOST_ICONS);
   }
}
