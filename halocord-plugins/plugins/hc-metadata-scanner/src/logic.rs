//! Reads EXIF, GPS, PNG text chunks and Stable Diffusion settings out of a picture's bytes.

use std::fmt::Write as _;

/// The most text a compressed PNG chunk may grow to, so a zip bomb can't eat memory.
const INFLATE_LIMIT: usize = 1 << 20;

/// What a scan found.
#[derive(Default, Debug, PartialEq)]
pub struct Report {
   pub dimensions: Option<(u32, u32)>,
   pub exif:       Vec<(String, String)>,
   pub gps:        Option<Gps>,
   pub chunks:     Vec<Chunk>,
   pub sd:         Option<Sd>,
}

#[derive(Debug, PartialEq)]
pub struct Gps {
   pub latitude:  f64,
   pub longitude: f64,
   pub altitude:  Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct Chunk {
   pub keyword:    String,
   pub text:       String,
   pub compressed: bool,
}

/// Stable Diffusion's `parameters` text, split up.
#[derive(Default, Debug, PartialEq)]
pub struct Sd {
   pub prompt:   String,
   pub negative: Option<String>,
   pub settings: Vec<(String, String)>,
}

/// An EXIF value before it is shown.
#[derive(Clone, Debug, PartialEq)]
enum Tag {
   Text(String),
   Numbers(Vec<f64>),
   Bytes(usize),
}

impl Tag {
   fn show(&self) -> String {
      match self {
         Self::Text(text) => text.clone(),
         Self::Numbers(list) => {
            list.iter().map(|n| number(*n)).collect::<Vec<_>>().join(", ")
         },
         Self::Bytes(count) => format!("{count} bytes"),
      }
   }

   fn numbers(&self) -> Option<&[f64]> {
      match self {
         Self::Numbers(list) => Some(list),
         _ => None,
      }
   }
}

fn number(n: f64) -> String {
   if n.fract() == 0.0 && n.abs() < 1e15 {
      format!("{n:.0}")
   } else {
      let text = format!("{n:.6}");
      text.trim_end_matches('0').trim_end_matches('.').to_owned()
   }
}

fn name(tag: u16) -> String {
   let known = match tag {
      0x0001 => "GPSLatitudeRef",
      0x0002 => "GPSLatitude",
      0x0003 => "GPSLongitudeRef",
      0x0004 => "GPSLongitude",
      0x0005 => "GPSAltitudeRef",
      0x0006 => "GPSAltitude",
      0x0007 => "GPSTimeStamp",
      0x0008 => "GPSSatellites",
      0x0009 => "GPSStatus",
      0x001D => "GPSDateStamp",
      0x010E => "ImageDescription",
      0x010F => "Make",
      0x0110 => "Model",
      0x0112 => "Orientation",
      0x011A => "XResolution",
      0x011B => "YResolution",
      0x0128 => "ResolutionUnit",
      0x0131 => "Software",
      0x0132 => "DateTime",
      0x013B => "Artist",
      0x013C => "HostComputer",
      0x8298 => "Copyright",
      0x829A => "ExposureTime",
      0x829D => "FNumber",
      0x8822 => "ExposureProgram",
      0x8827 => "ISOSpeedRatings",
      0x9003 => "DateTimeOriginal",
      0x9004 => "DateTimeDigitized",
      0x9201 => "ShutterSpeedValue",
      0x9202 => "ApertureValue",
      0x9203 => "BrightnessValue",
      0x9204 => "ExposureBiasValue",
      0x9205 => "MaxApertureValue",
      0x9206 => "SubjectDistance",
      0x9207 => "MeteringMode",
      0x9208 => "LightSource",
      0x9209 => "Flash",
      0x920A => "FocalLength",
      0x927C => "MakerNote",
      0x9286 => "UserComment",
      0xA001 => "ColorSpace",
      0xA002 => "PixelXDimension",
      0xA003 => "PixelYDimension",
      0xA405 => "FocalLengthIn35mmFilm",
      0xA432 => "LensSpecification",
      0xA433 => "LensMake",
      0xA434 => "LensModel",
      _ => return format!("Tag 0x{tag:04X}"),
   };
   known.to_owned()
}

/// Reads big or little endian numbers out of a slice, answering `None` past its end.
#[derive(Clone, Copy)]
struct View<'a> {
   data:   &'a [u8],
   little: bool,
}

impl View<'_> {
   fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
      self.data.get(at..at.checked_add(N)?)?.try_into().ok()
   }

   fn u16(&self, at: usize) -> Option<u16> {
      let raw = self.bytes::<2>(at)?;
      Some(if self.little { u16::from_le_bytes(raw) } else { u16::from_be_bytes(raw) })
   }

   fn u32(&self, at: usize) -> Option<u32> {
      let raw = self.bytes::<4>(at)?;
      Some(if self.little { u32::from_le_bytes(raw) } else { u32::from_be_bytes(raw) })
   }

   fn i32(&self, at: usize) -> Option<i32> {
      self.u32(at).map(|n| n.cast_signed())
   }
}

/// Text up to the first NUL, read as Latin-1 like the original.
fn latin(bytes: &[u8]) -> String {
   bytes.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect()
}

/// The tags of a TIFF block (EXIF), following the EXIF and GPS sub-blocks.
fn tiff(data: &[u8]) -> Vec<(u16, Tag)> {
   let little = match data.get(..2) {
      Some(b"II") => true,
      Some(b"MM") => false,
      _ => return Vec::new(),
   };
   let view = View { data, little };
   if view.u16(2) != Some(0x2A) {
      return Vec::new();
   }
   let mut tags = Vec::new();
   let mut queue = vec![view.u32(4).unwrap_or(0) as usize];
   let mut seen = Vec::new();
   while let Some(offset) = queue.pop() {
      if offset == 0 || seen.contains(&offset) || seen.len() > 8 {
         continue;
      }
      seen.push(offset);
      let Some(entries) = view.u16(offset) else {
         continue;
      };
      for index in 0..usize::from(entries) {
         let entry = offset + 2 + index * 12;
         let (Some(tag), Some(kind), Some(count), Some(pointer)) =
            (view.u16(entry), view.u16(entry + 2), view.u32(entry + 4), view.u32(entry + 8))
         else {
            break;
         };
         let count = count as usize;
         let size = match kind {
            3 => 2,
            4 | 9 => 4,
            5 | 10 => 8,
            _ => 1,
         };
         let Some(length) = count.checked_mul(size) else {
            continue;
         };
         let at = if length <= 4 { entry + 8 } else { pointer as usize };
         if at.checked_add(length).is_none_or(|end| end > data.len()) {
            continue;
         }
         let value = match kind {
            2 => Tag::Text(latin(&data[at..at + length]).trim().to_owned()),
            3 => Tag::Numbers((0..count).filter_map(|i| view.u16(at + i * 2)).map(f64::from).collect()),
            4 => Tag::Numbers((0..count).filter_map(|i| view.u32(at + i * 4)).map(f64::from).collect()),
            9 => Tag::Numbers((0..count).filter_map(|i| view.i32(at + i * 4)).map(f64::from).collect()),
            5 | 10 => {
               Tag::Numbers(
                  (0..count)
                     .filter_map(|i| {
                        let (top, bottom) = if kind == 5 {
                           (f64::from(view.u32(at + i * 8)?), f64::from(view.u32(at + i * 8 + 4)?))
                        } else {
                           (f64::from(view.i32(at + i * 8)?), f64::from(view.i32(at + i * 8 + 4)?))
                        };
                        Some(if bottom == 0.0 { top } else { top / bottom })
                     })
                     .collect(),
               )
            },
            _ if count == 1 => Tag::Numbers(vec![f64::from(data[at])]),
            _ => Tag::Bytes(count),
         };
         if tag == 0x8769 || tag == 0x8825 {
            queue.push(pointer as usize);
         } else {
            tags.push((tag, value));
         }
      }
   }
   tags
}

/// Degrees from `[degrees, minutes, seconds]` and N, S, E or W.
#[must_use]
pub fn coordinate(parts: &[f64], reference: &str) -> Option<f64> {
   let [degrees, minutes, seconds, ..] = parts else {
      return None;
   };
   let value = degrees + minutes / 60.0 + seconds / 3600.0;
   Some(if matches!(reference, "S" | "W") { -value } else { value })
}

fn add_exif(report: &mut Report, tags: Vec<(u16, Tag)>) {
   let find = |wanted: u16| tags.iter().find(|(tag, _)| *tag == wanted).map(|(_, value)| value);
   let text = |wanted| find(wanted).map(Tag::show).unwrap_or_default();
   let latitude = find(0x0002).and_then(Tag::numbers).and_then(|parts| coordinate(parts, &text(0x0001)));
   let longitude = find(0x0004).and_then(Tag::numbers).and_then(|parts| coordinate(parts, &text(0x0003)));
   if let (Some(latitude), Some(longitude)) = (latitude, longitude)
      && !text(0x0001).is_empty()
      && !text(0x0003).is_empty()
   {
      let altitude = find(0x0006).and_then(Tag::numbers).and_then(|list| list.first().copied()).map(|alt| {
         if find(0x0005).and_then(Tag::numbers).and_then(|list| list.first().copied()) == Some(1.0) {
            -alt
         } else {
            alt
         }
      });
      report.gps = Some(Gps { latitude, longitude, altitude });
   }
   if report.dimensions.is_none() {
      let side = |tag| find(tag).and_then(Tag::numbers).and_then(|list| list.first().copied());
      if let (Some(width), Some(height)) = (side(0xA002), side(0xA003)) {
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "read from a u16 or u32")]
         let size = (width as u32, height as u32);
         report.dimensions = Some(size);
      }
   }
   report.exif = tags.into_iter().map(|(tag, value)| (name(tag), value.show())).collect();
}

fn jpeg(data: &[u8], report: &mut Report) {
   let view = View { data, little: false };
   let mut at = 2;
   while at + 1 < data.len() {
      if data[at] != 0xFF {
         at += 1;
         continue;
      }
      while data.get(at) == Some(&0xFF) {
         at += 1;
      }
      let Some(&marker) = data.get(at) else {
         return;
      };
      at += 1;
      if matches!(marker, 0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7) {
         continue;
      }
      let Some(length) = view.u16(at).map(usize::from) else {
         return;
      };
      if length < 2 {
         return;
      }
      if marker == 0xE1 && data.get(at + 2..at + 8) == Some(b"Exif\0\0") {
         let end = (at + length).min(data.len());
         if let Some(block) = data.get(at + 8..end) {
            add_exif(report, tiff(block));
         }
         return;
      }
      if (marker == 0xC0 || marker == 0xC2)
         && let (Some(height), Some(width)) = (view.u16(at + 3), view.u16(at + 5))
      {
         report.dimensions = Some((u32::from(width), u32::from(height)));
      }
      at += length;
   }
}

fn webp(data: &[u8], report: &mut Report) {
   let view = View { data, little: true };
   let mut at = 12;
   while at + 8 < data.len() {
      let kind = &data[at..at + 4];
      let Some(size) = view.u32(at + 4).map(|n| n as usize) else {
         return;
      };
      let body = at + 8;
      let chunk = data.get(body..body.saturating_add(size).min(data.len())).unwrap_or_default();
      let three = |i: usize| -> Option<u32> {
         Some(u32::from(*chunk.get(i)?) | u32::from(*chunk.get(i + 1)?) << 8 | u32::from(*chunk.get(i + 2)?) << 16)
      };
      match kind {
         b"EXIF" => {
            let block = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk);
            add_exif(report, tiff(block));
         },
         b"VP8X" => {
            if let (Some(width), Some(height)) = (three(4), three(7)) {
               report.dimensions = Some((width + 1, height + 1));
            }
         },
         b"VP8 " if report.dimensions.is_none() && chunk.get(3..6) == Some(&[0x9D, 0x01, 0x2A]) => {
            let side = View { data: chunk, little: true };
            if let (Some(width), Some(height)) = (side.u16(6), side.u16(8)) {
               report.dimensions = Some((u32::from(width & 0x3FFF), u32::from(height & 0x3FFF)));
            }
         },
         b"VP8L" if report.dimensions.is_none() && chunk.first() == Some(&0x2F) => {
            if let Some(bits) = (View { data: chunk, little: true }).u32(1) {
               report.dimensions = Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1));
            }
         },
         _ => {},
      }
      at = body.saturating_add((size + 1) & !1);
   }
}

fn png(data: &[u8], report: &mut Report) {
   let view = View { data, little: false };
   let mut at = 8;
   while at + 12 <= data.len() {
      let Some(length) = view.u32(at).map(|n| n as usize) else {
         return;
      };
      let kind = &data[at + 4..at + 8];
      let body = at + 8;
      let Some(chunk) = body.checked_add(length).and_then(|end| data.get(body..end)) else {
         return;
      };
      let split = chunk.iter().position(|&b| b == 0).unwrap_or(chunk.len());
      let keyword = latin(&chunk[..split]);
      let rest = chunk.get(split + 1..).unwrap_or_default();
      let found = match kind {
         b"IHDR" => {
            let side = View { data: chunk, little: false };
            if let (Some(width), Some(height)) = (side.u32(0), side.u32(4)) {
               report.dimensions = Some((width, height));
            }
            None
         },
         b"tEXt" => Some((latin(rest), false)),
         b"zTXt" => {
            match rest.split_first() {
               Some((0, packed)) => zlib(packed).map(|bytes| (String::from_utf8_lossy(&bytes).into_owned(), true)),
               _ => None,
            }
         },
         b"iTXt" => itxt(rest),
         b"IEND" => return,
         _ => None,
      };
      if let Some((text, compressed)) = found {
         if keyword == "parameters" {
            report.sd = Some(stable_diffusion(&text));
         }
         report.chunks.push(Chunk { keyword, text, compressed });
      }
      at = body + length + 4;
   }
}

/// An iTXt body after its keyword: flag, method, language, translated keyword, then the text.
fn itxt(rest: &[u8]) -> Option<(String, bool)> {
   let (&flag, rest) = rest.split_first()?;
   let (&method, rest) = rest.split_first()?;
   let language = rest.iter().position(|&b| b == 0)?;
   let rest = &rest[language + 1..];
   let translated = rest.iter().position(|&b| b == 0)?;
   let text = &rest[translated + 1..];
   if flag == 1 {
      if method != 0 {
         return None;
      }
      let bytes = zlib(text)?;
      Some((String::from_utf8_lossy(&bytes).into_owned(), true))
   } else {
      Some((String::from_utf8_lossy(text).into_owned(), false))
   }
}

/// Splits Stable Diffusion's `parameters` text into the prompt, the negative prompt and the
/// `Steps: 20, Sampler: Euler` settings line.
#[must_use]
pub fn stable_diffusion(raw: &str) -> Sd {
   let mut result = Sd::default();
   let mut prompt = Vec::new();
   let mut negative = Vec::new();
   let mut state = 0;
   for line in raw.split('\n') {
      let trimmed = line.trim();
      if let Some(rest) = trimmed.strip_prefix("Negative prompt:") {
         state = 1;
         negative.push(rest.trim().to_owned());
      } else if ["Steps:", "Seed:", "CFG scale:", "Sampler:"].iter().any(|p| trimmed.starts_with(p)) {
         state = 2;
         for pair in trimmed.split(',') {
            if let Some((key, value)) = pair.split_once(':') {
               result.settings.push((key.trim().to_owned(), value.trim().to_owned()));
            }
         }
      } else if state == 0 {
         prompt.push(line.to_owned());
      } else if state == 1 {
         negative.push(line.to_owned());
      }
   }
   result.prompt = prompt.join("\n").trim().to_owned();
   if !negative.is_empty() {
      result.negative = Some(negative.join("\n").trim().to_owned());
   }
   result
}

/// Scans a JPEG, WebP or PNG. Anything else comes back empty.
#[must_use]
pub fn scan(data: &[u8]) -> Report {
   let mut report = Report::default();
   if data.starts_with(&[0xFF, 0xD8]) {
      jpeg(data, &mut report);
   } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
      webp(data, &mut report);
   } else if data.starts_with(b"\x89PNG") {
      png(data, &mut report);
   }
   report
}

/// `1.5 MB` style sizes.
#[must_use]
pub fn size(bytes: usize) -> String {
   const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
   #[expect(clippy::cast_precision_loss, reason = "a file size shown to two places")]
   let mut value = bytes as f64;
   let mut unit = 0;
   while value >= 1024.0 && unit < UNITS.len() - 1 {
      value /= 1024.0;
      unit += 1;
   }
   if unit == 0 {
      format!("{bytes} B")
   } else {
      format!("{} {}", number((value * 100.0).round() / 100.0), UNITS[unit])
   }
}

/// A map link for a spot.
#[must_use]
pub fn map_url(gps: &Gps, osm: bool) -> String {
   let (lat, lng) = (number(gps.latitude), number(gps.longitude));
   if osm {
      format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lng}#map=16/{lat}/{lng}")
   } else {
      format!("https://www.google.com/maps/search/?api=1&query={lat},{lng}")
   }
}

/// The report as plain text, each value cut to `limit` characters (0 keeps all of it).
#[must_use]
pub fn render(file: &str, kind: &str, bytes: usize, report: &Report, limit: usize) -> String {
   let cut = |text: &str| -> String {
      if limit == 0 || text.chars().count() <= limit {
         text.to_owned()
      } else {
         let short = text.chars().take(limit).collect::<String>();
         format!("{short}...")
      }
   };
   let mut out = format!("{file}\n{kind}, {}", size(bytes));
   if let Some((width, height)) = report.dimensions {
      let _ = write!(out, ", {width} x {height}");
   }
   if let Some(gps) = &report.gps {
      let _ = write!(out, "\n\nLocation: {}, {}", number(gps.latitude), number(gps.longitude));
      if let Some(altitude) = gps.altitude {
         let _ = write!(out, ", {} m up", number(altitude));
      }
   }
   if let Some(sd) = &report.sd {
      let _ = write!(out, "\n\nPrompt: {}", cut(&sd.prompt));
      if let Some(negative) = &sd.negative {
         let _ = write!(out, "\nNegative: {}", cut(negative));
      }
      for (key, value) in &sd.settings {
         let _ = write!(out, "\n{key}: {}", cut(value));
      }
   }
   if !report.exif.is_empty() {
      out.push_str("\n\nEXIF");
      for (key, value) in &report.exif {
         let _ = write!(out, "\n{key}: {}", cut(value));
      }
   }
   let chunks = report.chunks.iter().filter(|chunk| report.sd.is_none() || chunk.keyword != "parameters");
   let mut first = true;
   for chunk in chunks {
      if first {
         out.push_str("\n\nPNG text");
         first = false;
      }
      let packed = if chunk.compressed { " (compressed)" } else { "" };
      let _ = write!(out, "\n{}{packed}: {}", chunk.keyword, cut(&chunk.text));
   }
   if report.exif.is_empty() && report.chunks.is_empty() {
      out.push_str("\n\nNo metadata found.");
   }
   out
}

// Inflate (RFC 1950 and 1951), enough for PNG text chunks.

struct Bits<'a> {
   data: &'a [u8],
   at:   usize,
   held: u32,
   have: u32,
}

impl Bits<'_> {
   fn take(&mut self, count: u32) -> Option<u32> {
      while self.have < count {
         let byte = *self.data.get(self.at)?;
         self.at += 1;
         self.held |= u32::from(byte) << self.have;
         self.have += 8;
      }
      let value = self.held & ((1u32 << count) - 1);
      self.held >>= count;
      self.have -= count;
      Some(value)
   }

   fn align(&mut self) {
      self.held = 0;
      self.have = 0;
   }
}

struct Huffman {
   counts:  [u16; 16],
   symbols: Vec<u16>,
}

impl Huffman {
   fn new(lengths: &[u8]) -> Self {
      let mut counts = [0u16; 16];
      for &length in lengths {
         counts[usize::from(length)] += 1;
      }
      counts[0] = 0;
      let mut offsets = [0u16; 16];
      for len in 1..15 {
         offsets[len + 1] = offsets[len] + counts[len];
      }
      let mut symbols = vec![0u16; lengths.len()];
      for (symbol, &length) in lengths.iter().enumerate() {
         if length != 0 {
            let slot = &mut offsets[usize::from(length)];
            symbols[usize::from(*slot)] = u16::try_from(symbol).unwrap_or(0);
            *slot += 1;
         }
      }
      Self { counts, symbols }
   }

   fn decode(&self, bits: &mut Bits<'_>) -> Option<u16> {
      let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
      for len in 1..16 {
         code |= bits.take(1)?.cast_signed();
         let count = i32::from(self.counts[len]);
         if code - first < count {
            return self.symbols.get(usize::try_from(index + code - first).ok()?).copied();
         }
         index += count;
         first = (first + count) << 1;
         code <<= 1;
      }
      None
   }
}

const LENGTH_BASE: [u16; 29] = [
   3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163,
   195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
   1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073,
   4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
   0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

fn codes(bits: &mut Bits<'_>, out: &mut Vec<u8>, lengths: &Huffman, distances: &Huffman) -> Option<()> {
   loop {
      let symbol = usize::from(lengths.decode(bits)?);
      if symbol < 256 {
         out.push(u8::try_from(symbol).ok()?);
      } else if symbol == 256 {
         return Some(());
      } else {
         let index = symbol - 257;
         let length = usize::from(*LENGTH_BASE.get(index)?)
            + bits.take(u32::from(LENGTH_EXTRA[index]))? as usize;
         let which = usize::from(distances.decode(bits)?);
         let distance = usize::from(*DIST_BASE.get(which)?) + bits.take(u32::from(DIST_EXTRA[which]))? as usize;
         if distance > out.len() {
            return None;
         }
         let start = out.len() - distance;
         for i in 0..length {
            out.push(out[start + i]);
         }
      }
      if out.len() > INFLATE_LIMIT {
         return None;
      }
   }
}

fn dynamic(bits: &mut Bits<'_>) -> Option<(Huffman, Huffman)> {
   const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
   let literal_count = bits.take(5)? as usize + 257;
   let distance_count = bits.take(5)? as usize + 1;
   let code_count = bits.take(4)? as usize + 4;
   let mut code_lengths = [0u8; 19];
   for &slot in &ORDER[..code_count] {
      code_lengths[slot] = u8::try_from(bits.take(3)?).ok()?;
   }
   let code = Huffman::new(&code_lengths);
   let mut lengths = Vec::with_capacity(literal_count + distance_count);
   while lengths.len() < literal_count + distance_count {
      let symbol = code.decode(bits)?;
      let (value, repeat) = match symbol {
         0..=15 => (u8::try_from(symbol).ok()?, 1),
         16 => (*lengths.last()?, 3 + bits.take(2)?),
         17 => (0, 3 + bits.take(3)?),
         _ => (0, 11 + bits.take(7)?),
      };
      for _ in 0..repeat {
         lengths.push(value);
      }
   }
   if lengths.len() > literal_count + distance_count {
      return None;
   }
   Some((Huffman::new(&lengths[..literal_count]), Huffman::new(&lengths[literal_count..])))
}

/// Raw deflate data back to bytes, or `None` when it is broken or grows past a megabyte.
#[must_use]
pub fn inflate(data: &[u8]) -> Option<Vec<u8>> {
   let mut bits = Bits { data, at: 0, held: 0, have: 0 };
   let mut out = Vec::new();
   loop {
      let last = bits.take(1)? == 1;
      match bits.take(2)? {
         0 => {
            bits.align();
            let stored = View { data, little: true };
            let length = usize::from(stored.u16(bits.at)?);
            let start = bits.at + 4;
            out.extend_from_slice(data.get(start..start + length)?);
            bits.at = start + length;
         },
         1 => {
            let mut fixed = [0u8; 288];
            fixed[..144].fill(8);
            fixed[144..256].fill(9);
            fixed[256..280].fill(7);
            fixed[280..].fill(8);
            codes(&mut bits, &mut out, &Huffman::new(&fixed), &Huffman::new(&[5; 30]))?;
         },
         2 => {
            let (lengths, distances) = dynamic(&mut bits)?;
            codes(&mut bits, &mut out, &lengths, &distances)?;
         },
         _ => return None,
      }
      if out.len() > INFLATE_LIMIT {
         return None;
      }
      if last {
         return Some(out);
      }
   }
}

/// A zlib stream (two header bytes, deflate, checksum) back to bytes.
#[must_use]
pub fn zlib(data: &[u8]) -> Option<Vec<u8>> {
   let [method, flags, ..] = data else {
      return None;
   };
   if method & 0x0F != 8 || (u16::from(*method) << 8 | u16::from(*flags)) % 31 != 0 {
      return None;
   }
   inflate(&data[2..])
}

#[cfg(test)]
mod tests {
   use super::*;

   fn png_chunk(kind: &[u8], body: &[u8]) -> Vec<u8> {
      let mut out = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
      out.extend_from_slice(kind);
      out.extend_from_slice(body);
      out.extend_from_slice(&[0, 0, 0, 0]);
      out
   }

   // zlib.compress(b"hello hello hello hello world", 9)
   const PACKED: [u8; 21] = [
      0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0xc0, 0x20, 0xcb, 0xf3, 0x8b, 0x72, 0x52,
      0x00, 0xa3, 0x8a, 0x0a, 0xf9,
   ];

   #[test]
   fn inflates_zlib() {
      let text = zlib(&PACKED).unwrap();
      assert_eq!(text, b"hello hello hello hello world");
      assert_eq!(zlib(&[0x78, 0x01, 0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c']).unwrap(), b"abc");
      assert_eq!(zlib(&[0, 0]), None);
   }

   #[test]
   fn png_text_and_size() {
      let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
      let mut ihdr = 640u32.to_be_bytes().to_vec();
      ihdr.extend_from_slice(&480u32.to_be_bytes());
      ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
      file.extend(png_chunk(b"IHDR", &ihdr));
      file.extend(png_chunk(
         b"tEXt",
         b"parameters\0a cat\nNegative prompt: dog\nSteps: 20, Sampler: Euler a, Seed: 42",
      ));
      let mut ztxt = b"Comment\0\0".to_vec();
      ztxt.extend_from_slice(&PACKED);
      file.extend(png_chunk(b"zTXt", &ztxt));
      file.extend(png_chunk(b"iTXt", b"Title\0\0\0en\0\0Hi"));
      file.extend(png_chunk(b"IEND", b""));
      let report = scan(&file);
      assert_eq!(report.dimensions, Some((640, 480)));
      assert_eq!(report.chunks.len(), 3);
      assert_eq!(report.chunks[1].text, "hello hello hello hello world");
      assert!(report.chunks[1].compressed);
      assert_eq!(report.chunks[2].text, "Hi");
      let sd = report.sd.as_ref().unwrap();
      assert_eq!(sd.prompt, "a cat");
      assert_eq!(sd.negative.as_deref(), Some("dog"));
      assert_eq!(sd.settings[1], ("Sampler".to_owned(), "Euler a".to_owned()));
      let text = render("a.png", "image/png", 2048, &report, 0);
      assert!(text.contains("2 KB, 640 x 480"));
      assert!(text.contains("Prompt: a cat"));
      assert!(text.contains("Comment (compressed): hello"));
      assert!(!text.contains("parameters:"));
   }

   fn ifd(entries: &[(u16, u16, u32, u32)], next: u32) -> Vec<u8> {
      let mut out = u16::try_from(entries.len()).unwrap().to_le_bytes().to_vec();
      for &(tag, kind, count, value) in entries {
         out.extend_from_slice(&tag.to_le_bytes());
         out.extend_from_slice(&kind.to_le_bytes());
         out.extend_from_slice(&count.to_le_bytes());
         out.extend_from_slice(&value.to_le_bytes());
      }
      out.extend_from_slice(&next.to_le_bytes());
      out
   }

   #[test]
   fn jpeg_exif_with_gps() {
      // TIFF header (8), main IFD at 8 with Make and a GPS pointer, GPS IFD after, then data.
      let main_len = 2 + 2 * 12 + 4;
      let gps_at = 8 + main_len;
      let gps_len = 2 + 4 * 12 + 4;
      let data_at = gps_at + gps_len;
      let mut tiff_block = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
      tiff_block.extend(ifd(
         &[(0x010F, 2, 4, u32::from_le_bytes(*b"Sony")), (0x8825, 4, 1, u32::try_from(gps_at).unwrap())],
         0,
      ));
      let data = u32::try_from(data_at).unwrap();
      tiff_block.extend(ifd(
         &[
            (0x0001, 2, 2, u32::from_le_bytes(*b"S\0\0\0")),
            (0x0002, 5, 3, data),
            (0x0003, 2, 2, u32::from_le_bytes(*b"E\0\0\0")),
            (0x0004, 5, 3, data + 24),
         ],
         0,
      ));
      for (top, bottom) in [(33, 1), (30, 1), (0, 1), (151, 1), (12, 1), (36, 1)] {
         tiff_block.extend_from_slice(&u32::to_le_bytes(top));
         tiff_block.extend_from_slice(&u32::to_le_bytes(bottom));
      }
      let mut file = vec![0xFF, 0xD8, 0xFF, 0xE1];
      file.extend_from_slice(&u16::try_from(tiff_block.len() + 8).unwrap().to_be_bytes());
      file.extend_from_slice(b"Exif\0\0");
      file.extend(tiff_block);
      file.extend_from_slice(&[0xFF, 0xD9]);
      let report = scan(&file);
      assert_eq!(report.exif[0], ("Make".to_owned(), "Sony".to_owned()));
      let gps = report.gps.unwrap();
      assert!((gps.latitude + 33.5).abs() < 1e-9);
      assert!((gps.longitude - 151.21).abs() < 1e-9);
      assert_eq!(
         map_url(&gps, false),
         "https://www.google.com/maps/search/?api=1&query=-33.5,151.21"
      );
   }

   #[test]
   fn webp_size_and_junk() {
      let mut file = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
      file.extend_from_slice(&[0, 0, 0, 0, 0x7F, 0x02, 0, 0xDF, 0x01, 0]);
      assert_eq!(scan(&file).dimensions, Some((640, 480)));
      assert_eq!(scan(b"GIF89a"), Report::default());
      assert_eq!(scan(&[0xFF, 0xD8, 0xFF]), Report::default());
      assert!(render("x.gif", "image/gif", 5, &Report::default(), 0).ends_with("No metadata found."));
   }

   #[test]
   fn sizes_and_cuts() {
      assert_eq!(size(512), "512 B");
      assert_eq!(size(1536), "1.5 KB");
      let report = Report {
         exif: vec![("Model".to_owned(), "abcdefgh".to_owned())],
         ..Report::default()
      };
      assert!(render("a", "b", 1, &report, 3).contains("Model: abc..."));
   }
}
