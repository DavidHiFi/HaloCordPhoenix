//! The glow around a call tile's picture when the picture is not a filled
//! square: it follows the picture's own outline, as the web plugin's
//! `filter: drop-shadow(...)` on the avatar did, in place of a rounded box.
//!
//! GPUI draws no shadows of pictures, so the picture's opacity is read here,
//! once per avatar, and each layer of the glow ([`SHELLS`]) becomes a few
//! bands of markers that cover what lies within its reach of the outline. The
//! scene colors and fades them like the rounded glow ([`crate::voice_meters`]).

use std::{
   collections::HashMap,
   io::Read as _,
   sync::{
      Arc,
      Mutex,
      PoisonError,
   },
};

use crate::voice_meters::{
   GLOW_REACH,
   SHELLS,
};

const CDN: &str = "https://cdn.discordapp.com/";
/// The size the outline is read at: enough for a tile's picture, small to
/// fetch.
const READ_AT: u16 = 128;
/// Pictures whose outline is kept before all are forgotten.
const KEPT: usize = 256;
/// The share of its rounded square a picture must fill to count as filled,
/// keeping the rounded glow.
const FILLED: f32 = 0.97;
/// The opacity from which a pixel counts as part of the picture.
const SOLID: u8 = 128;
/// The most rows of bands a layer is cut into, so a large picture costs no
/// more than a small one.
const ROWS: usize = 64;
/// The largest picture read, in either direction.
const LARGEST: u32 = 4096;

/// A picture's opacity, a byte a pixel, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alpha {
   width:  usize,
   height: usize,
   data:   Vec<u8>,
}

/// A rectangle, in pixels from the picture's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
   pub x: f32,
   pub y: f32,
   pub w: f32,
   pub h: f32,
}

/// The glow of one picture at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
   /// Per entry of [`SHELLS`], the bands covering what lies within its reach.
   pub layers: Vec<Vec<Band>>,
   /// What all of them lie in: the picture and [`GLOW_REACH`] around it.
   pub extent: Band,
}

impl Outline {
   /// How many bands make the glow.
   pub fn bands(&self) -> usize {
      self.layers.iter().map(Vec::len).sum()
   }
}

/// What is known of one avatar's outline.
enum Known {
   Reading,
   Failed,
   Read(Arc<Alpha>),
}

struct Entry {
   known: Known,
   /// The outline last cut, for a picture of the side and corners it holds.
   cut:   Option<([u32; 2], Option<Arc<Outline>>)>,
}

static OUTLINES: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);

/// The glow following `avatar`'s outline at a picture of `side` pixels with
/// corners of `radius`. `None` while the avatar is being read, when it can't
/// be, and when it fills its rounded square, which keeps the rounded glow.
/// The first ask reads the avatar in the background and redraws the tiles once
/// it lands.
pub fn outline(avatar: &str, side: f32, radius: f32) -> Option<Arc<Outline>> {
   let key = [side.to_bits(), radius.to_bits()];
   let alpha = {
      let mut outlines = OUTLINES.lock().unwrap_or_else(PoisonError::into_inner);
      let outlines = outlines.get_or_insert_with(HashMap::new);
      if let Some(entry) = outlines.get(avatar) {
         match &entry.known {
            Known::Read(alpha) => {
               if let Some((cut_for, cut)) = &entry.cut
                  && *cut_for == key
               {
                  return cut.clone();
               }
               Arc::clone(alpha)
            },
            Known::Reading | Known::Failed => return None,
         }
      } else {
         if outlines.len() >= KEPT {
            outlines.clear();
         }
         outlines.insert(avatar.to_owned(), Entry {
            known: Known::Reading,
            cut:   None,
         });
         read(avatar);
         return None;
      }
   };
   let cut = shape(&alpha, side, radius).map(Arc::new);
   let mut outlines = OUTLINES.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(entry) = outlines.as_mut().and_then(|outlines| outlines.get_mut(avatar)) {
      entry.cut = Some((key, cut.clone()));
   }
   cut
}

/// Fetches `avatar` as a PNG, its first frame if it moves, and keeps its
/// opacity.
fn read(avatar: &str) {
   let (kept, source) = (avatar.to_owned(), source(avatar));
   let inside = kept.clone();
   let spawned = std::thread::Builder::new()
      .name("sunbird-avatar-outline".to_owned())
      .spawn(move || {
         let alpha = phoenix_runtime::fetch::get(&source)
            .ok()
            .and_then(|png| decode_alpha(&png));
         if alpha.is_none() {
            log::debug!("voice tiles: no outline for {source}");
         }
         let landed = alpha.is_some();
         let mut outlines = OUTLINES.lock().unwrap_or_else(PoisonError::into_inner);
         if let Some(entry) = outlines.as_mut().and_then(|outlines| outlines.get_mut(&inside)) {
            entry.known = alpha.map_or(Known::Failed, |alpha| Known::Read(Arc::new(alpha)));
         }
         drop(outlines);
         if landed {
            crate::accessories::invalidate_discord_windows();
         }
      });
   if spawned.is_err() {
      let mut outlines = OUTLINES.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(entry) = outlines.as_mut().and_then(|outlines| outlines.get_mut(&kept)) {
         entry.known = Known::Failed;
      }
   }
}

/// The PNG of `avatar`, a path on the CDN without an extension. Animated
/// avatars give their first frame as a PNG too.
fn source(avatar: &str) -> String {
   if avatar.starts_with("embed/") {
      format!("{CDN}{avatar}.png")
   } else {
      format!("{CDN}{avatar}.png?size={READ_AT}")
   }
}

/// The glow following `alpha`'s outline when drawn `side` pixels square with
/// corners of `radius`, `None` when it fills that rounded square or shows
/// nothing.
pub fn shape(alpha: &Alpha, side: f32, radius: f32) -> Option<Outline> {
   if !(1.0..=4096.0).contains(&side) || alpha.width == 0 || alpha.height == 0 {
      return None;
   }
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "a positive side under 4096"
   )]
   let n = side.round().max(1.0) as usize;
   let scale = side / n as f32;
   let radius = (radius / scale).clamp(0.0, n as f32 / 2.0);
   let pad = usize::from(GLOW_REACH) + 1;
   let wide = n + 2 * pad;
   let mut solid = vec![false; wide * wide];
   let (mut inside, mut filled) = (0usize, 0usize);
   for y in 0..n {
      for x in 0..n {
         if !rounded(x, y, n, radius) {
            continue;
         }
         inside += 1;
         if alpha.at(x, y, n) >= SOLID {
            filled += 1;
            solid[(y + pad) * wide + x + pad] = true;
         }
      }
   }
   #[expect(clippy::cast_precision_loss, reason = "pixel counts far below 2^24")]
   let full = filled as f32 >= FILLED * inside as f32;
   if filled == 0 || full {
      return None;
   }
   let distance = distances(&solid, wide);
   let rows = wide.div_ceil(ROWS).max(2);
   let to_px = |cells: usize| cells as f32 * scale;
   let layers = SHELLS
      .iter()
      .map(|&reach| {
         // A pixel's center within `reach` and a half of the nearest pixel
         // of the picture's is within `reach` of its edge.
         let within = (f32::from(reach) + 0.5).powi(2);
         bands(&distance, wide, rows, within)
            .into_iter()
            .map(|[x, y, w, h]| Band {
               x: to_px(x) - to_px(pad),
               y: to_px(y) - to_px(pad),
               w: to_px(w),
               h: to_px(h),
            })
            .collect()
      })
      .collect();
   Some(Outline {
      layers,
      extent: Band {
         x: -to_px(pad),
         y: -to_px(pad),
         w: to_px(wide),
         h: to_px(wide),
      },
   })
}

impl Alpha {
   /// The opacity at pixel `x`, `y` of the picture drawn `n` pixels square.
   fn at(&self, x: usize, y: usize, n: usize) -> u8 {
      let pick = |at: usize, of: usize| ((2 * at + 1) * of / (2 * n)).min(of - 1);
      self.data[pick(y, self.height) * self.width + pick(x, self.width)]
   }
}

/// Whether pixel `x`, `y`'s center is inside an `n` pixel square with
/// corners of `radius`.
fn rounded(x: usize, y: usize, n: usize, radius: f32) -> bool {
   let n = n as f32;
   let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
   let dx = (radius - cx).max(cx - (n - radius)).max(0.0);
   let dy = (radius - cy).max(cy - (n - radius)).max(0.0);
   dx * dx + dy * dy <= radius * radius
}

/// The squared distance from each cell of a `wide` square grid to the nearest
/// `solid` one, exactly, by Felzenszwalb and Huttenlocher's two passes.
fn distances(solid: &[bool], wide: usize) -> Vec<f32> {
   const FAR: f32 = 1e20;
   let mut grid: Vec<f32> = solid.iter().map(|&s| if s { 0.0 } else { FAR }).collect();
   let mut line = vec![0.0; wide];
   let mut out = vec![0.0; wide];
   for x in 0..wide {
      for y in 0..wide {
         line[y] = grid[y * wide + x];
      }
      lower_envelope(&line, &mut out);
      for y in 0..wide {
         grid[y * wide + x] = out[y];
      }
   }
   for y in 0..wide {
      line.copy_from_slice(&grid[y * wide..(y + 1) * wide]);
      lower_envelope(&line, &mut out);
      grid[y * wide..(y + 1) * wide].copy_from_slice(&out);
   }
   grid
}

/// One dimension of [`distances`]: `out[q]` is the least `f[p] + (q - p)^2`.
fn lower_envelope(f: &[f32], out: &mut [f32]) {
   let n = f.len();
   let mut hull = vec![0usize; n];
   let mut from = vec![0.0f32; n + 1];
   let mut k = 0;
   from[0] = f32::NEG_INFINITY;
   from[1] = f32::INFINITY;
   let cross = |q: usize, p: usize| {
      let (q2, p2) = ((q * q) as f32, (p * p) as f32);
      ((f[q] + q2) - (f[p] + p2)) / (2.0 * (q as f32 - p as f32))
   };
   for q in 1..n {
      let mut s = cross(q, hull[k]);
      while s <= from[k] {
         k -= 1;
         s = cross(q, hull[k]);
      }
      k += 1;
      hull[k] = q;
      from[k] = s;
      from[k + 1] = f32::INFINITY;
   }
   k = 0;
   for (q, slot) in out.iter_mut().enumerate() {
      while from[k + 1] < q as f32 {
         k += 1;
      }
      let p = hull[k];
      let d = q as f32 - p as f32;
      *slot = d.mul_add(d, f[p]);
   }
}

/// The rectangles, `[x, y, w, h]` in cells, covering the cells of a `wide`
/// square grid whose squared `distance` is at most `within`. Rows go `rows`
/// cells at a time, each taking the runs of its middle line, and rows with
/// the same runs merge.
fn bands(distance: &[f32], wide: usize, rows: usize, within: f32) -> Vec<[usize; 4]> {
   let mut done: Vec<[usize; 4]> = Vec::new();
   // The rectangles still growing down, and their runs.
   let mut open: Vec<[usize; 4]> = Vec::new();
   let mut top = 0;
   while top < wide {
      let tall = rows.min(wide - top);
      let line = top + tall / 2;
      let mut runs = Vec::new();
      let mut start = None;
      for x in 0..=wide {
         let lit = x < wide && distance[line * wide + x] <= within;
         match (lit, start) {
            (true, None) => start = Some(x),
            (false, Some(from)) => {
               runs.push([from, x - from]);
               start = None;
            },
            _ => {},
         }
      }
      let same = open.len() == runs.len()
         && open
            .iter()
            .zip(&runs)
            .all(|(band, run)| band[0] == run[0] && band[2] == run[1]);
      if same {
         for band in &mut open {
            band[3] += tall;
         }
      } else {
         done.append(&mut open);
         open = runs.iter().map(|&[x, w]| [x, top, w, tall]).collect();
      }
      top += tall;
   }
   done.append(&mut open);
   done
}

/// The opacity of a non-interlaced PNG, `None` for anything else or a broken
/// one. Pictures without transparency come back fully opaque.
pub fn decode_alpha(png: &[u8]) -> Option<Alpha> {
   const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
   let mut rest = png.strip_prefix(SIGNATURE)?;
   let mut header = None;
   let mut packed = Vec::new();
   let mut clear: Option<Vec<u8>> = None;
   while rest.len() >= 12 {
      let len = usize::try_from(u32::from_be_bytes(rest[..4].try_into().ok()?)).ok()?;
      let kind = &rest[4..8];
      let data = rest.get(8..8 + len)?;
      match kind {
         b"IHDR" if data.len() == 13 => header = Some(data.to_vec()),
         b"tRNS" => clear = Some(data.to_vec()),
         b"IDAT" => packed.extend_from_slice(data),
         b"IEND" => break,
         _ => {},
      }
      rest = rest.get(12 + len..)?;
   }
   let header = header?;
   let word = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap_or_default());
   let (width, height) = (word(0), word(4));
   let (depth, color, interlace) = (header[8], header[9], header[12]);
   if width == 0 || height == 0 || width > LARGEST || height > LARGEST || interlace != 0 {
      return None;
   }
   // Samples a pixel, and where its opacity is among them.
   let samples = match color {
      0 | 3 => 1,
      2 => 3,
      4 => 2,
      6 => 4,
      _ => return None,
   };
   let fine = match color {
      0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
      3 => matches!(depth, 1 | 2 | 4 | 8),
      _ => matches!(depth, 8 | 16),
   };
   if !fine {
      return None;
   }
   let (width, height) = (width as usize, height as usize);
   let bits = samples * usize::from(depth);
   let stride = (width * bits).div_ceil(8);
   let step = bits.div_ceil(8);
   let mut raw = Vec::with_capacity((stride + 1) * height);
   flate2::read::ZlibDecoder::new(packed.as_slice())
      .take(((stride + 1) * height) as u64)
      .read_to_end(&mut raw)
      .ok()?;
   if raw.len() < (stride + 1) * height {
      return None;
   }
   let lines = unfilter(&raw, stride, step, height)?;
   let mut data = Vec::with_capacity(width * height);
   for line in lines.chunks_exact(stride) {
      for x in 0..width {
         data.push(opacity(line, x, color, depth, clear.as_deref()));
      }
   }
   Some(Alpha {
      width,
      height,
      data,
   })
}

/// Undoes PNG's per-line filters, `step` bytes a pixel.
fn unfilter(raw: &[u8], stride: usize, step: usize, height: usize) -> Option<Vec<u8>> {
   let mut out = vec![0u8; stride * height];
   for y in 0..height {
      let filter = raw[y * (stride + 1)];
      let line = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
      let (done, now) = out.split_at_mut(y * stride);
      let above = done.get(done.len().saturating_sub(stride)..).filter(|_| y > 0);
      let now = &mut now[..stride];
      for i in 0..stride {
         let a = if i >= step { now[i - step] } else { 0 };
         let b = above.map_or(0, |above| above[i]);
         let c = if i >= step { above.map_or(0, |above| above[i - step]) } else { 0 };
         let guess = match filter {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
            4 => paeth(a, b, c),
            _ => return None,
         };
         now[i] = line[i].wrapping_add(guess);
      }
   }
   Some(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
   let p = i16::from(a) + i16::from(b) - i16::from(c);
   let (pa, pb, pc) = (
      (p - i16::from(a)).abs(),
      (p - i16::from(b)).abs(),
      (p - i16::from(c)).abs(),
   );
   if pa <= pb && pa <= pc {
      a
   } else if pb <= pc {
      b
   } else {
      c
   }
}

/// Pixel `x`'s opacity on an unfiltered `line`.
fn opacity(line: &[u8], x: usize, color: u8, depth: u8, clear: Option<&[u8]>) -> u8 {
   let wide = depth == 16;
   // The `index`th sample of pixel `x`, its high byte when 16 bits wide, and
   // the whole sample for `tRNS`.
   let sample = |samples: usize, index: usize| -> (u8, u16) {
      if wide {
         let at = (x * samples + index) * 2;
         (line[at], u16::from_be_bytes([line[at], line[at + 1]]))
      } else {
         let byte = line[x * samples + index];
         (byte, u16::from(byte))
      }
   };
   match color {
      4 => sample(2, 1).0,
      6 => sample(4, 3).0,
      2 => {
         let rgb = [0, 1, 2].map(|index| sample(3, index).1);
         let keyed = clear.filter(|clear| clear.len() >= 6).is_some_and(|clear| {
            (0..3).all(|i| u16::from_be_bytes([clear[2 * i], clear[2 * i + 1]]) == rgb[i])
         });
         if keyed { 0 } else { 255 }
      },
      _ => {
         let packed = if depth < 8 {
            let per = 8 / usize::from(depth);
            let byte = line[x / per];
            let shift = 8 - usize::from(depth) * (x % per + 1);
            u16::from((byte >> shift) & ((1u8 << depth) - 1))
         } else {
            sample(1, 0).1
         };
         if color == 3 {
            clear
               .and_then(|clear| clear.get(usize::from(packed)).copied())
               .unwrap_or(255)
         } else {
            let keyed = clear
               .filter(|clear| clear.len() >= 2)
               .is_some_and(|clear| u16::from_be_bytes([clear[0], clear[1]]) == packed);
            if keyed { 0 } else { 255 }
         }
      },
   }
}

#[cfg(test)]
mod tests {
   use std::io::Write as _;

   use super::*;

   /// A PNG of `pixels`, RGBA rows, each line under `filter`.
   fn png(width: u32, height: u32, rgba: &[u8], filter: u8) -> Vec<u8> {
      let stride = width as usize * 4;
      let mut raw = Vec::new();
      for (y, line) in rgba.chunks_exact(stride).enumerate() {
         raw.push(filter);
         for (i, &byte) in line.iter().enumerate() {
            let a = if i >= 4 { line[i - 4] } else { 0 };
            let b = if y > 0 { rgba[(y - 1) * stride + i] } else { 0 };
            let c = if y > 0 && i >= 4 { rgba[(y - 1) * stride + i - 4] } else { 0 };
            let guess = match filter {
               1 => a,
               2 => b,
               3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
               4 => paeth(a, b, c),
               _ => 0,
            };
            raw.push(byte.wrapping_sub(guess));
         }
      }
      let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
      z.write_all(&raw).unwrap();
      let packed = z.finish().unwrap();
      let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
      let mut chunk = |kind: &[u8], data: &[u8]| {
         out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
         out.extend_from_slice(kind);
         out.extend_from_slice(data);
         out.extend_from_slice(&[0; 4]);
      };
      let mut header = width.to_be_bytes().to_vec();
      header.extend_from_slice(&height.to_be_bytes());
      header.extend_from_slice(&[8, 6, 0, 0, 0]);
      chunk(b"IHDR", &header);
      chunk(b"IDAT", &packed);
      chunk(b"IEND", &[]);
      out
   }

   fn alpha_of(width: usize, height: usize, at: impl Fn(f32, f32) -> u8) -> Alpha {
      let mut data = Vec::new();
      for y in 0..height {
         for x in 0..width {
            data.push(at(x as f32 + 0.5, y as f32 + 0.5));
         }
      }
      Alpha {
         width,
         height,
         data,
      }
   }

   /// A Reuleaux triangle, the owner's kind of see-through avatar, `side`
   /// pixels square.
   fn reuleaux(side: usize) -> Alpha {
      let s = side as f32;
      let w = s * 0.9;
      let h = w * 3f32.sqrt() / 2.0;
      let top = (s - h) / 2.0;
      let corners = [(s / 2.0, top), (s / 2.0 - w / 2.0, top + h), (s / 2.0 + w / 2.0, top + h)];
      alpha_of(side, side, |x, y| {
         let inside = corners.iter().all(|&(cx, cy)| (x - cx).hypot(y - cy) <= w);
         if inside { 255 } else { 0 }
      })
   }

   fn covers(outline: &Outline, layer: usize, x: f32, y: f32) -> bool {
      outline.layers[layer]
         .iter()
         .any(|b| (b.x..b.x + b.w).contains(&x) && (b.y..b.y + b.h).contains(&y))
   }

   #[test]
   fn every_filter_decodes_to_the_same_opacity() {
      let mut rgba = Vec::new();
      for i in 0..(5 * 4) {
         let i = u8::try_from(i).unwrap();
         rgba.extend_from_slice(&[i * 7, 255 - i, i * 3, i.wrapping_mul(37)]);
      }
      let wanted: Vec<u8> = rgba.chunks_exact(4).map(|px| px[3]).collect();
      for filter in 0..=4 {
         let alpha = decode_alpha(&png(5, 4, &rgba, filter)).unwrap();
         assert_eq!((alpha.width, alpha.height), (5, 4));
         assert_eq!(alpha.data, wanted, "filter {filter}");
      }
   }

   #[test]
   fn broken_or_interlaced_pictures_are_not_read() {
      let good = png(2, 2, &[255; 16], 0);
      assert!(decode_alpha(&good).is_some());
      assert_eq!(decode_alpha(&good[..good.len() / 2]), None);
      assert_eq!(decode_alpha(b"GIF89a"), None);
      let mut interlaced = good.clone();
      // The interlace byte, the last of the header's data.
      interlaced[8 + 8 + 12] = 1;
      assert_eq!(decode_alpha(&interlaced), None);
   }

   #[test]
   fn a_palette_takes_its_opacity_from_trns() {
      let line = [0b0001_1011u8];
      let clear = [0u8, 64, 255];
      let got: Vec<u8> = (0..4).map(|x| opacity(&line, x, 3, 2, Some(&clear))).collect();
      // Indexes 0, 1, 2, 3: the last has no entry, so is opaque.
      assert_eq!(got, [0, 64, 255, 255]);
      assert_eq!(opacity(&[7, 7, 7], 0, 2, 8, Some(&[0, 7, 0, 7, 0, 7])), 0);
      assert_eq!(opacity(&[7, 7, 8], 0, 2, 8, Some(&[0, 7, 0, 7, 0, 7])), 255);
   }

   #[test]
   fn distances_are_euclidean() {
      let wide = 21;
      let mut solid = vec![false; wide * wide];
      solid[10 * wide + 10] = true;
      let d = distances(&solid, wide);
      for y in 0..wide {
         for x in 0..wide {
            let (dx, dy) = (x as f32 - 10.0, y as f32 - 10.0);
            assert!((d[y * wide + x] - (dx * dx + dy * dy)).abs() < 1e-3, "{x},{y}");
         }
      }
   }

   #[test]
   fn filled_avatars_keep_the_rounded_glow() {
      let full = alpha_of(128, 128, |_, _| 255);
      for radius in [0.0, 6.0, 60.0] {
         assert_eq!(shape(&full, 120.0, radius), None);
      }
      // A round picture drawn round is just as filled.
      let round = alpha_of(128, 128, |x, y| if (x - 64.0).hypot(y - 64.0) <= 64.0 { 255 } else { 0 });
      assert_eq!(shape(&round, 120.0, 60.0), None);
      // Wholly clear shows nothing to glow around.
      assert_eq!(shape(&alpha_of(16, 16, |_, _| 0), 120.0, 6.0), None);
   }

   #[test]
   fn a_round_picture_in_a_square_glows_round() {
      let round = alpha_of(128, 128, |x, y| if (x - 64.0).hypot(y - 64.0) <= 64.0 { 255 } else { 0 });
      let outline = shape(&round, 120.0, 6.0).unwrap();
      let last = SHELLS.len() - 1;
      // Right outside the circle's side, but not out at the square's corner.
      assert!(covers(&outline, 0, 60.0, -0.5) && covers(&outline, 0, 120.5, 60.0));
      assert!(!covers(&outline, last, -5.0, -5.0));
      assert!(!covers(&outline, last, 125.0, 125.0));
      // Its farthest layer reaches about as far as the rounded glow does.
      let reach = f32::from(GLOW_REACH);
      assert!(covers(&outline, last, 60.0, -reach + 1.5));
      assert!(!covers(&outline, last, 60.0, -reach - 2.5));
   }

   #[test]
   fn a_reuleaux_triangle_glows_along_its_sides() {
      let alpha = reuleaux(128);
      let outline = shape(&alpha, 120.0, 6.0).unwrap();
      // The triangle's topmost pixel, moved into the drawn size: just above
      // it the nearest layer covers, and well above it no layer does.
      let (mut top, mut top_x) = (usize::MAX, 0);
      for y in 0..alpha.height {
         for x in 0..alpha.width {
            if alpha.data[y * alpha.width + x] >= SOLID && y < top {
               top = y;
               top_x = x;
            }
         }
      }
      let scale = 120.0 / 128.0;
      let (x, y) = ((top_x as f32 + 0.5) * scale, top as f32 * scale - 0.25);
      assert!(covers(&outline, 0, x, y));
      assert!(!covers(&outline, SHELLS.len() - 1, x, y - 15.0));
      // At the square's empty top corners there is no near glow.
      assert!(!covers(&outline, 2, 10.0, 10.0) && !covers(&outline, 2, 110.0, 10.0));
      // Each layer holds the one inside it.
      for layer in 1..SHELLS.len() {
         for b in &outline.layers[layer - 1] {
            let (x, y) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
            assert!(covers(&outline, layer, x, y), "{layer} at {x},{y}");
         }
      }
      // Every band stays inside the extent, which stays inside the glow room.
      let e = outline.extent;
      for b in outline.layers.iter().flatten() {
         assert!(b.x >= e.x - 0.01 && b.y >= e.y - 0.01);
         assert!(b.x + b.w <= e.x + e.w + 0.01 && b.y + b.h <= e.y + e.h + 0.01);
      }
      assert!(-e.x <= f32::from(GLOW_REACH) + 1.01);
   }

   #[test]
   fn the_glow_costs_the_same_at_any_size() {
      for side in [40.0, 120.0, 300.0] {
         let outline = shape(&reuleaux(128), side, side * 0.05).unwrap();
         assert!(outline.bands() <= SHELLS.len() * 2 * ROWS, "{side}: {}", outline.bands());
         assert!(outline.layers.iter().all(|layer| !layer.is_empty()));
      }
   }

   #[test]
   fn a_large_picture_keeps_its_place() {
      let outline = shape(&reuleaux(128), 240.0, 12.0).unwrap();
      let small = shape(&reuleaux(128), 120.0, 6.0).unwrap();
      // Cut at the same sizes in its own pixels: twice as far, near enough.
      let (a, b) = (outline.extent, small.extent);
      assert!((a.w - (240.0 + 2.0 * (b.w - 120.0) / 2.0)).abs() < 1.01);
   }

   #[test]
   fn the_outline_comes_from_the_cdn_as_a_png() {
      assert_eq!(source("avatars/1/a_b2"), "https://cdn.discordapp.com/avatars/1/a_b2.png?size=128");
      assert_eq!(source("embed/avatars/3"), "https://cdn.discordapp.com/embed/avatars/3.png");
   }
}
