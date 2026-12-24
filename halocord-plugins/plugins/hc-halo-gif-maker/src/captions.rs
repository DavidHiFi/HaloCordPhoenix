//! What GifMaker draws on a GIF: a caption on a white strip above the picture, or a speech bubble
//! over the top of it. Each is made once as a see-through layer and laid over every frame. Plain
//! `image` and `ab_glyph` code with no Sunbird calls, so a host build can test it.

use ab_glyph::{
   Font,
   FontVec,
   PxScale,
   ScaleFont,
   point,
};
use image::{
   Rgba,
   RgbaImage,
   imageops,
};

const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);
/// The space around a caption, each side.
const PADDING: f32 = 10.0;
/// How much of the bubble's edge the tip's foot covers.
const TIP_WIDTH: f32 = 0.2;
/// How far the tip's white reaches past its foot, to cover the bubble's outline there.
const TIP_OVERLAP: f32 = 5.0;

type Point = (f32, f32);

#[expect(clippy::cast_precision_loss, reason = "picture sizes are far below 2^23")]
const fn real(value: u32) -> f32 {
   value as f32
}

/// The scale that draws `font` at `size` CSS pixels, which measure the em square.
fn scale(font: &FontVec, size: f32) -> PxScale {
   let em = font.units_per_em().unwrap_or(1000.0);
   PxScale::from(size * font.height_unscaled() / em)
}

fn text_width(font: &FontVec, size: f32, text: &str) -> f32 {
   let scaled = font.as_scaled(scale(font, size));
   let mut width = 0.0;
   let mut last = None;
   for letter in text.chars() {
      let glyph = scaled.glyph_id(letter);
      if let Some(last) = last {
         width += scaled.kern(last, glyph);
      }
      width += scaled.h_advance(glyph);
      last = Some(glyph);
   }
   width
}

/// `text` broken at spaces into lines no wider than `most` by `measure`. A longer word keeps a line
/// to itself.
pub fn wrap(text: &str, most: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
   let mut lines = Vec::new();
   let mut line = String::new();
   for word in text.split(' ') {
      let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
      if measure(&longer) > most && !line.is_empty() {
         lines.push(std::mem::replace(&mut line, word.to_owned()));
      } else {
         line = longer;
      }
   }
   if !line.is_empty() {
      lines.push(line);
   }
   lines
}

/// The white strip with `text` in black, `width` wide and as tall as the text needs. None without
/// text.
pub fn strip(font: &FontVec, text: &str, size: f32, width: u32) -> Option<RgbaImage> {
   let lines = wrap(text, real(width) - 2.0 * PADDING, |line| text_width(font, size, line));
   if lines.is_empty() {
      return None;
   }
   let line_height = size * 1.2;
   #[expect(clippy::cast_precision_loss, reason = "a caption has few lines")]
   let area = lines.len() as f32 * line_height + 2.0 * PADDING;
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "above zero")]
   let height = area.ceil() as u32;
   let mut strip = RgbaImage::from_pixel(width, height, WHITE);
   let scaled = font.as_scaled(scale(font, size));
   // A canvas's "top" is the top of the em square, shared out by the font's ascent and descent.
   let ascent = size * scaled.ascent() / (scaled.ascent() - scaled.descent());
   let mut top = (real(height) - area) / 2.0 + PADDING;
   for line in &lines {
      let mut left = (real(width) - text_width(font, size, line)) / 2.0;
      let mut last = None;
      for letter in line.chars() {
         let id = scaled.glyph_id(letter);
         if let Some(last) = last {
            left += scaled.kern(last, id);
         }
         let glyph = id.with_scale_and_position(scaled.scale(), point(left, top + ascent));
         left += scaled.h_advance(id);
         last = Some(id);
         let Some(outline) = font.outline_glyph(glyph) else {
            continue;
         };
         let bounds = outline.px_bounds();
         #[expect(clippy::cast_possible_truncation, reason = "whole pixels near the strip")]
         let (from_x, from_y) = (bounds.min.x as i64, bounds.min.y as i64);
         outline.draw(|x, y, cover| {
            let (x, y) = (from_x + i64::from(x), from_y + i64::from(y));
            if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y))
               && x < width
               && y < height
            {
               lay(strip.get_pixel_mut(x, y), 0, cover);
            }
         });
      }
      top += line_height;
   }
   Some(strip)
}

/// Lays `shade` of grey over `under`, covering `cover` (0 to 1) of it.
fn lay(under: &mut Rgba<u8>, shade: u8, cover: f32) {
   let cover = cover.clamp(0.0, 1.0);
   if cover <= 0.0 {
      return;
   }
   let below = f32::from(under[3]) / 255.0 * (1.0 - cover);
   let alpha = cover + below;
   let grey = |old: u8| (f32::from(shade) * cover + f32::from(old) * below) / alpha;
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
   let whole = |value: f32| value.round().clamp(0.0, 255.0) as u8;
   *under =
      Rgba([whole(grey(under[0])), whole(grey(under[1])), whole(grey(under[2])), whole(alpha * 255.0)]);
}

/// Where the bubble's tip points and where its foot sits along the edge (0 to 0.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
   pub across: f32,
   pub down:   f32,
   pub base:   f32,
}

/// The bubble's lower edge at `along` (0 left, 1 right): a gentle dip from a tenth of the height.
fn edge(along: f32, width: f32, height: f32) -> Point {
   (width * along, height * (0.1 + 0.2 * along * (1.0 - along)))
}

/// `from` moved `distance` further away from `tip`.
fn away(from: Point, tip: Point, distance: f32) -> Point {
   let (x, y) = (from.0 - tip.0, from.1 - tip.1);
   let length = x.hypot(y);
   if length == 0.0 {
      return from;
   }
   (from.0 + x * distance / length, from.1 + y * distance / length)
}

/// How far `at` is from the line between `a` and `b`.
fn distance(at: Point, a: Point, b: Point) -> f32 {
   let (dx, dy) = (b.0 - a.0, b.1 - a.1);
   let length = dx * dx + dy * dy;
   let along = if length == 0.0 {
      0.0
   } else {
      (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / length).clamp(0.0, 1.0)
   };
   (at.0 - a.0 - along * dx).hypot(at.1 - a.1 - along * dy)
}

/// How much of the pixel at `at` a 2 px line along `points` covers.
fn stroke(at: Point, points: &[Point]) -> f32 {
   let nearest = points
      .windows(2)
      .map(|ends| distance(at, ends[0], ends[1]))
      .fold(f32::INFINITY, f32::min);
   (1.5 - nearest).clamp(0.0, 1.0)
}

/// How much of the pixel at `at` the triangle covers.
fn triangle(at: Point, corners: [Point; 3]) -> f32 {
   let [a, b, c] = corners;
   let turn = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
   if turn == 0.0 {
      return 0.0;
   }
   let inside = [(a, b), (b, c), (c, a)]
      .iter()
      .map(|(from, to)| {
         let (dx, dy) = (to.0 - from.0, to.1 - from.1);
         let side = dx * (at.1 - from.1) - dy * (at.0 - from.0);
         side * turn.signum() / dx.hypot(dy).max(f32::EPSILON)
      })
      .fold(f32::INFINITY, f32::min);
   (inside + 0.5).clamp(0.0, 1.0)
}

/// The speech bubble as a see-through layer the size of the picture.
pub fn bubble(width: u32, height: u32, tip: Tip) -> RgbaImage {
   let (wide, tall) = (real(width), real(height));
   let curve: Vec<Point> = (0u8..=64).map(|at| edge(f32::from(at) / 64.0, wide, tall)).collect();
   let point = (tip.across, tip.down);
   let feet = [edge(tip.base, wide, tall), edge(tip.base + TIP_WIDTH, wide, tall)];
   let white = [away(feet[0], point, TIP_OVERLAP), point, away(feet[1], point, TIP_OVERLAP)];
   let outline = [feet[0], point, feet[1]];
   let mut layer = RgbaImage::new(width, height);
   for (x, y, pixel) in layer.enumerate_pixels_mut() {
      let at = (real(x) + 0.5, real(y) + 0.5);
      let lower = edge(at.0 / wide, wide, tall).1;
      lay(pixel, 255, lower - real(y));
      // Only pixels near the curve can touch its outline.
      if (at.1 - lower).abs() < 4.0 + tall / wide {
         lay(pixel, 0, stroke(at, &curve));
      }
      lay(pixel, 255, triangle(at, white));
      lay(pixel, 0, stroke(at, &outline));
   }
   layer
}

/// What goes on every frame.
pub enum Layer {
   None,
   /// A strip above the picture.
   Strip(RgbaImage),
   /// A layer over the picture.
   Bubble(RgbaImage),
}

impl Layer {
   /// `picture` with this on it.
   pub fn on(&self, mut picture: RgbaImage) -> RgbaImage {
      match self {
         Self::None => picture,
         Self::Strip(strip) => {
            let mut whole = RgbaImage::new(picture.width(), picture.height() + strip.height());
            imageops::replace(&mut whole, strip, 0, 0);
            imageops::replace(&mut whole, &picture, 0, i64::from(strip.height()));
            whole
         },
         Self::Bubble(layer) => {
            imageops::overlay(&mut picture, layer, 0, 0);
            picture
         },
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   #[expect(clippy::cast_precision_loss, reason = "short test lines")]
   fn wraps_at_spaces() {
      let letters = |line: &str| line.len() as f32;
      assert_eq!(wrap("one two three", 7.0, letters), ["one two", "three"]);
      assert_eq!(wrap("enormous a b", 4.0, letters), ["enormous", "a b"]);
      assert!(wrap("", 4.0, letters).is_empty());
   }

   #[test]
   fn draws_the_bubble() {
      let tip = Tip { across: 80.0, down: 80.0, base: 0.1 };
      let layer = bubble(256, 256, tip);
      assert_eq!(*layer.get_pixel(128, 2), WHITE);
      assert_eq!(layer.get_pixel(250, 200)[3], 0);
      // Inside the tip, between its foot and its point.
      assert_eq!(*layer.get_pixel(68, 55), WHITE);
      let edge = layer.get_pixel(200, 33);
      assert!(edge[3] > 0);
   }

   #[test]
   fn a_strip_adds_height() {
      let strip = Layer::Strip(RgbaImage::from_pixel(4, 3, WHITE));
      let whole = strip.on(RgbaImage::from_pixel(4, 5, Rgba([1, 2, 3, 255])));
      assert_eq!(whole.dimensions(), (4, 8));
      assert_eq!(*whole.get_pixel(0, 0), WHITE);
      assert_eq!(*whole.get_pixel(0, 3), Rgba([1, 2, 3, 255]));
   }
}
