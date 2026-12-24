//! ZIP reading and the listing rules, kept free of host calls so they can be
//! tested.

pub const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp"];
pub const TEXT_EXTENSIONS: [&str; 28] = [
   "c", "cpp", "cs", "css", "csv", "go", "h", "html", "java", "js", "json", "jsx", "log", "lua",
   "md", "php", "py", "rs", "scss", "sh", "svg", "toml", "ts", "tsx", "txt", "xml", "yaml", "yml",
];
pub const TOO_LARGE: &str = "ZIP is too large to preview.";

const EOCD: u32 = 0x0605_4B50;
const CENTRAL: u32 = 0x0201_4B50;
const LOCAL: u32 = 0x0403_4B50;
/// The end record is 22 bytes and may be followed by a comment of up to 65535.
const EOCD_SEARCH: usize = 22 + 65_535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Image,
   Text,
   Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
   pub path:      String,
   pub name:      String,
   pub extension: String,
   pub size:      u64,
   pub packed:    u64,
   pub method:    u16,
   pub encrypted: bool,
   pub local:     u64,
}

impl Entry {
   pub fn kind(&self, max_preview: u64) -> Kind {
      if self.encrypted || !matches!(self.method, 0 | 8) {
         return Kind::Unsupported;
      }
      kind(&self.extension, self.size, max_preview)
   }
}

#[derive(Debug, Default)]
pub struct Archive {
   pub entries:   Vec<Entry>,
   pub truncated: bool,
}

pub fn kind(extension: &str, size: u64, max_preview: u64) -> Kind {
   if size > max_preview {
      Kind::Unsupported
   } else if IMAGE_EXTENSIONS.contains(&extension) {
      Kind::Image
   } else if TEXT_EXTENSIONS.contains(&extension) {
      Kind::Text
   } else {
      Kind::Unsupported
   }
}

pub fn is_zip(name: &str) -> bool {
   name.rsplit_once('.').is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("zip"))
}

/// The `<channel>/<attachment>/<name>?query` part of a Discord attachment link,
/// or `None` for any other link, so the preview only ever fetches from
/// Discord's file host.
pub fn attachment_path(url: &str) -> Option<String> {
   let rest = url.strip_prefix("https://")?;
   let (host, rest) = rest.split_once('/')?;
   if !host.eq_ignore_ascii_case("cdn.discordapp.com")
      && !host.eq_ignore_ascii_case("media.discordapp.net")
   {
      return None;
   }
   let path = rest.strip_prefix("attachments/")?;
   let path = path.split('#').next().unwrap_or(path);
   if path.contains('\\') || path.contains("..") || path.contains("://") || path.starts_with('/') {
      return None;
   }
   let bare = path.split('?').next().unwrap_or(path);
   let parts: Vec<&str> = bare.split('/').collect();
   let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
   (parts.len() >= 3
      && digits(parts[0])
      && digits(parts[1])
      && parts[2..].iter().all(|part| !part.is_empty()))
   .then(|| path.to_owned())
}

pub fn normalize(path: &str) -> String {
   path.trim_start_matches('/').replace('\\', "/")
}

pub fn file_name(path: &str) -> &str {
   match path.rsplit('/').next() {
      Some(name) if !name.is_empty() => name,
      _ => path,
   }
}

pub fn extension(path: &str) -> String {
   let name = file_name(path);
   name
      .rfind('.')
      .map_or_else(String::new, |dot| name[dot + 1..].to_ascii_lowercase())
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
   Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn find_end(bytes: &[u8]) -> Option<usize> {
   if bytes.len() < 22 {
      return None;
   }
   let lowest = bytes.len().saturating_sub(EOCD_SEARCH);
   (lowest..=bytes.len() - 22)
      .rev()
      .find(|&at| u32_at(bytes, at) == Some(EOCD))
}

/// Reads the central directory: every file sorted by path, folders left out,
/// the first `max_entries` kept.
pub fn parse(bytes: &[u8], max_entries: usize) -> Result<Archive, String> {
   let end = find_end(bytes).ok_or("This file is not a ZIP archive.")?;
   let count = usize::from(u16_at(bytes, end + 10).ok_or("Damaged ZIP.")?);
   let start = u32_at(bytes, end + 16).ok_or("Damaged ZIP.")?;
   if start == u32::MAX || count == usize::from(u16::MAX) {
      return Err("ZIP64 archives are not supported.".to_owned());
   }
   let mut at = start as usize;
   let mut files = Vec::new();
   for _ in 0..count {
      if u32_at(bytes, at) != Some(CENTRAL) {
         return Err("Damaged ZIP.".to_owned());
      }
      let field = |offset: usize| u16_at(bytes, at + offset).ok_or("Damaged ZIP.");
      let wide = |offset: usize| u32_at(bytes, at + offset).ok_or("Damaged ZIP.");
      let flags = field(8)?;
      let method = field(10)?;
      let packed = wide(20)?;
      let size = wide(24)?;
      let name_len = usize::from(field(28)?);
      let extra_len = usize::from(field(30)?);
      let comment_len = usize::from(field(32)?);
      let local = wide(42)?;
      let raw = bytes
         .get(at + 46..at + 46 + name_len)
         .ok_or("Damaged ZIP.")?;
      let raw = String::from_utf8_lossy(raw).into_owned();
      at += 46 + name_len + extra_len + comment_len;
      if raw.ends_with('/') {
         continue;
      }
      files.push((raw, flags, method, packed, size, local));
   }
   files.sort_by(|a, b| a.0.cmp(&b.0));
   let truncated = files.len() > max_entries;
   let entries = files
      .into_iter()
      .take(max_entries)
      .map(|(raw, flags, method, packed, size, local)| {
         let path = normalize(&raw);
         Entry {
            name: file_name(&path).to_owned(),
            extension: extension(&path),
            path,
            size: u64::from(size),
            packed: u64::from(packed),
            method,
            encrypted: flags & 1 == 1,
            local: u64::from(local),
         }
      })
      .collect();
   Ok(Archive { entries, truncated })
}

/// The stored, still packed bytes of `entry`.
pub fn packed<'a>(bytes: &'a [u8], entry: &Entry) -> Result<&'a [u8], String> {
   let at = usize::try_from(entry.local).map_err(|_| "Damaged ZIP.")?;
   if u32_at(bytes, at) != Some(LOCAL) {
      return Err("Damaged ZIP.".to_owned());
   }
   let name_len = usize::from(u16_at(bytes, at + 26).ok_or("Damaged ZIP.")?);
   let extra_len = usize::from(u16_at(bytes, at + 28).ok_or("Damaged ZIP.")?);
   let data = at + 30 + name_len + extra_len;
   let len = usize::try_from(entry.packed).map_err(|_| "Damaged ZIP.")?;
   bytes
      .get(data..data + len)
      .ok_or_else(|| "Damaged ZIP.".to_owned())
}

/// The folders (sorted) and file indexes directly inside `current`.
pub fn visible(entries: &[Entry], current: &str) -> (Vec<String>, Vec<usize>) {
   let prefix = if current.is_empty() {
      String::new()
   } else {
      format!("{current}/")
   };
   let mut folders: Vec<String> = Vec::new();
   let mut files = Vec::new();
   for (index, entry) in entries.iter().enumerate() {
      let Some(rest) = entry.path.strip_prefix(&prefix) else {
         continue;
      };
      match rest.find('/') {
         None => files.push(index),
         Some(slash) => {
            let folder = &rest[..slash];
            if !folders.iter().any(|known| known == folder) {
               folders.push(folder.to_owned());
            }
         },
      }
   }
   folders.sort();
   (folders, files)
}

/// The breadcrumb: `/` for the top, then each folder with the path it opens.
pub fn crumbs(current: &str) -> Vec<(String, String)> {
   let mut out = vec![("/".to_owned(), String::new())];
   let mut path = String::new();
   for part in current.split('/').filter(|part| !part.is_empty()) {
      if !path.is_empty() {
         path.push('/');
      }
      path.push_str(part);
      out.push((part.to_owned(), path.clone()));
   }
   out
}

pub fn join(current: &str, folder: &str) -> String {
   if current.is_empty() {
      folder.to_owned()
   } else {
      format!("{current}/{folder}")
   }
}

#[expect(clippy::cast_precision_loss, reason = "shown to two decimals")]
pub fn format_bytes(bytes: u64) -> String {
   if bytes < 1024 {
      format!("{bytes} B")
   } else if bytes < 1024 * 1024 {
      format!("{:.2} KB", bytes as f64 / 1024.0)
   } else {
      format!("{:.2} MB", bytes as f64 / 1024.0 / 1024.0)
   }
}

pub fn mime(extension: &str) -> String {
   if extension == "jpg" {
      "image/jpeg".to_owned()
   } else {
      format!("image/{extension}")
   }
}

pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [
         chunk[0],
         *chunk.get(1).unwrap_or(&0),
         *chunk.get(2).unwrap_or(&0),
      ];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for i in 0..4 {
         if i <= chunk.len() {
            out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// The pixel size written in an image's header, for the formats the preview
/// shows.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
   let be16 = |at: usize| {
      Some(u32::from(u16::from_be_bytes(
         bytes.get(at..at + 2)?.try_into().ok()?,
      )))
   };
   let le16 = |at: usize| u16_at(bytes, at).map(u32::from);
   let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
   if bytes.starts_with(b"\x89PNG") {
      return Some((be32(16)?, be32(20)?));
   }
   if bytes.starts_with(b"GIF8") {
      return Some((le16(6)?, le16(8)?));
   }
   if bytes.starts_with(b"BM") {
      let width = u32_at(bytes, 18)?;
      let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?).unsigned_abs();
      return Some((width, height));
   }
   if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
      return match bytes.get(12..16)? {
         b"VP8X" => {
            let three = |at: usize| {
               Some(
                  u32::from(*bytes.get(at)?)
                     | u32::from(*bytes.get(at + 1)?) << 8
                     | u32::from(*bytes.get(at + 2)?) << 16,
               )
            };
            Some((three(24)? + 1, three(27)? + 1))
         },
         b"VP8 " => Some((le16(26)? & 0x3FFF, le16(28)? & 0x3FFF)),
         b"VP8L" => {
            let bits = u32_at(bytes, 21)?;
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
         },
         _ => None,
      };
   }
   if bytes.starts_with(&[0xFF, 0xD8]) {
      let mut at = 2;
      while at + 9 < bytes.len() {
         if bytes[at] != 0xFF {
            return None;
         }
         let marker = bytes[at + 1];
         let len = usize::try_from(be16(at + 2)?).ok()?;
         if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((be16(at + 7)?, be16(at + 5)?));
         }
         at += 2 + len;
      }
   }
   None
}

/// `width` by `height` shrunk to fit the box, keeping its shape.
pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
   if width == 0 || height == 0 {
      return (max_width, max_height);
   }
   let scale = f64::min(
      1.0,
      f64::min(
         f64::from(max_width) / f64::from(width),
         f64::from(max_height) / f64::from(height),
      ),
   );
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "within the box"
   )]
   let shrink = |len: u32| ((f64::from(len) * scale).round() as u32).max(1);
   (shrink(width), shrink(height))
}

#[cfg(test)]
mod tests {
   use super::*;

   /// A two-file stored ZIP with a folder entry.
   fn sample() -> Vec<u8> {
      let files: [(&str, &[u8]); 3] = [
         ("src/", b""),
         ("src/main.rs", b"fn main() {}"),
         ("a.txt", b"hi"),
      ];
      let mut out = Vec::new();
      let mut central = Vec::new();
      for (name, data) in files {
         let local = out.len() as u32;
         out.extend_from_slice(&LOCAL.to_le_bytes());
         out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
         out.extend_from_slice(&(data.len() as u32).to_le_bytes());
         out.extend_from_slice(&(data.len() as u32).to_le_bytes());
         out.extend_from_slice(&(name.len() as u16).to_le_bytes());
         out.extend_from_slice(&0u16.to_le_bytes());
         out.extend_from_slice(name.as_bytes());
         out.extend_from_slice(data);
         central.extend_from_slice(&CENTRAL.to_le_bytes());
         central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
         central.extend_from_slice(&(data.len() as u32).to_le_bytes());
         central.extend_from_slice(&(data.len() as u32).to_le_bytes());
         central.extend_from_slice(&(name.len() as u16).to_le_bytes());
         central.extend_from_slice(&[0; 12]);
         central.extend_from_slice(&local.to_le_bytes());
         central.extend_from_slice(name.as_bytes());
      }
      let start = out.len() as u32;
      out.extend_from_slice(&central);
      out.extend_from_slice(&EOCD.to_le_bytes());
      out.extend_from_slice(&[0, 0, 0, 0, 3, 0, 3, 0]);
      out.extend_from_slice(&(central.len() as u32).to_le_bytes());
      out.extend_from_slice(&start.to_le_bytes());
      out.extend_from_slice(&[0, 0]);
      out
   }

   #[test]
   fn reads_a_zip() {
      let bytes = sample();
      let archive = parse(&bytes, 1000).unwrap();
      let paths: Vec<&str> = archive.entries.iter().map(|e| e.path.as_str()).collect();
      assert_eq!(paths, ["a.txt", "src/main.rs"]);
      assert!(!archive.truncated);
      assert_eq!(
         packed(&bytes, &archive.entries[1]).unwrap(),
         b"fn main() {}"
      );
      assert_eq!(archive.entries[1].kind(10), Kind::Unsupported);
      assert_eq!(archive.entries[1].kind(100), Kind::Text);
      let short = parse(&bytes, 1).unwrap();
      assert_eq!(short.entries.len(), 1);
      assert!(short.truncated);
      assert!(parse(b"not a zip at all, sorry friend", 10).is_err());
   }

   #[test]
   fn lists_folders() {
      let entry = |path: &str| {
         Entry {
            path:      path.to_owned(),
            name:      file_name(path).to_owned(),
            extension: extension(path),
            size:      1,
            packed:    1,
            method:    0,
            encrypted: false,
            local:     0,
         }
      };
      let entries = [
         entry("b/x.md"),
         entry("a/y.md"),
         entry("top.txt"),
         entry("a/z/w.png"),
      ];
      assert_eq!(
         visible(&entries, ""),
         (vec!["a".to_owned(), "b".to_owned()], vec![2])
      );
      assert_eq!(visible(&entries, "a"), (vec!["z".to_owned()], vec![1]));
      assert_eq!(crumbs("a/z"), [
         ("/".to_owned(), String::new()),
         ("a".to_owned(), "a".to_owned()),
         ("z".to_owned(), "a/z".to_owned()),
      ]);
      assert_eq!(join("", "a"), "a");
      assert_eq!(join("a", "z"), "a/z");
   }

   #[test]
   fn checks_links_and_names() {
      assert!(is_zip("Pack.ZIP"));
      assert!(!is_zip("zip"));
      assert_eq!(
         attachment_path("https://cdn.discordapp.com/attachments/1/2/a.zip?ex=1").as_deref(),
         Some("1/2/a.zip?ex=1")
      );
      assert!(attachment_path("https://media.discordapp.net/attachments/1/2/a.zip").is_some());
      assert!(attachment_path("https://evil.example/attachments/1/2/a.zip").is_none());
      assert!(attachment_path("https://cdn.discordapp.com/attachments/1/x/a.zip").is_none());
      assert!(attachment_path("https://cdn.discordapp.com/attachments/1/2/../a.zip").is_none());
      assert!(attachment_path("https://cdn.discordapp.com/attachments/1/2/").is_none());
      assert_eq!(normalize("//a\\b.txt"), "a/b.txt");
      assert_eq!(extension("dir/Photo.JPG"), "jpg");
      assert_eq!(extension("Makefile"), "");
      assert_eq!(kind("png", 5, 10), Kind::Image);
      assert_eq!(kind("exe", 5, 10), Kind::Unsupported);
   }

   #[test]
   fn small_helpers() {
      assert_eq!(format_bytes(1023), "1023 B");
      assert_eq!(format_bytes(1536), "1.50 KB");
      assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MB");
      assert_eq!(mime("jpg"), "image/jpeg");
      assert_eq!(mime("webp"), "image/webp");
      assert_eq!(base64(b"Man"), "TWFu");
      assert_eq!(base64(b"Ma"), "TWE=");
      assert_eq!(base64(b"M"), "TQ==");
      assert_eq!(fit(2000, 1000, 800, 600), (800, 400));
      assert_eq!(fit(10, 10, 800, 600), (10, 10));
      let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
      png.extend_from_slice(&640u32.to_be_bytes());
      png.extend_from_slice(&480u32.to_be_bytes());
      assert_eq!(image_size(&png), Some((640, 480)));
      assert_eq!(image_size(b"GIF89a\x10\0\x20\0"), Some((16, 32)));
   }
}
