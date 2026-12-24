//! Turning a picture and the hand pictures into one looping GIF, one frame at a time, so
//! the plugin can let Sunbird breathe between steps (Sunbird stops async plugin code that
//! runs 5 s of CPU without waiting). Plain `image` code with no Sunbird calls, so a host
//! build can test it.

use std::{
   cell::RefCell,
   io::Write,
   rc::Rc,
};

use image::{
   Delay,
   Frame,
   ImageBuffer,
   Rgba,
   RgbaImage,
   codecs::gif::{
      GifEncoder,
      Repeat,
   },
   imageops::{
      self,
      FilterType,
   },
};

use crate::logic;

/// A writer the encoder owns while the maker keeps a way to the bytes.
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
   fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
      self.0.borrow_mut().extend_from_slice(bytes);
      Ok(bytes.len())
   }

   fn flush(&mut self) -> std::io::Result<()> {
      Ok(())
   }
}

/// Reads the first frame of a picture file's bytes (a GIF's pictures are animated, and
/// the first frame is the one the original draws).
pub fn decode(bytes: &[u8], what: &str) -> Result<RgbaImage, String> {
   image::load_from_memory(bytes)
      .map(|picture| picture.to_rgba8())
      .map_err(|err| format!("{what} isn't a picture I can read ({err})"))
}

/// `picture` shown at `width` by `height`: shrinking averages areas, which is fast on
/// big photos; growing smooths.
fn fitted(picture: &RgbaImage, width: u32, height: u32) -> RgbaImage {
   if picture.width() == width && picture.height() == height {
      return picture.clone();
   }
   let scale = f64::min(
      f64::from(width) / f64::from(picture.width()),
      f64::from(height) / f64::from(picture.height()),
   );
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within the frame")]
   let (inner_w, inner_h) = (
      ((f64::from(picture.width()) * scale).round() as u32).clamp(1, width),
      ((f64::from(picture.height()) * scale).round() as u32).clamp(1, height),
   );
   let resized = if scale < 1.0 {
      imageops::thumbnail(picture, inner_w, inner_h)
   } else {
      imageops::resize(picture, inner_w, inner_h, FilterType::Triangle)
   };
   if inner_w == width && inner_h == height {
      return resized;
   }
   let mut canvas: RgbaImage = ImageBuffer::from_pixel(width, height, Rgba([0, 0, 0, 0]));
   imageops::overlay(&mut canvas, &resized, i64::from((width - inner_w) / 2), i64::from((height - inner_h) / 2));
   canvas
}

/// A looping GIF being made, a frame at a time.
pub struct Maker {
   bytes:   Rc<RefCell<Vec<u8>>>,
   encoder: Option<GifEncoder<Shared>>,
   size:    u32,
   delay:   Delay,
   at:      usize,
}

impl Maker {
   /// A `size` by `size` GIF with each frame shown `delay_ms`.
   #[must_use]
   pub fn new(size: u32, delay_ms: u32) -> Self {
      Self {
         bytes:   Rc::new(RefCell::new(Vec::new())),
         encoder: None,
         size:    size.max(1),
         delay:   Delay::from_numer_denom_ms(delay_ms.max(20), 1),
         at:      0,
      }
   }

   /// Adds frame `at`: `picture` squashed where this frame of the pat puts it, under
   /// hand `hand` drawn over the whole GIF.
   pub fn push(&mut self, picture: &RgbaImage, hand: &RgbaImage) -> Result<(), String> {
      let (x, y, width, height) = logic::frame_box(self.at, self.size);
      self.at += 1;
      let mut canvas: RgbaImage = ImageBuffer::from_pixel(self.size, self.size, Rgba([0, 0, 0, 0]));
      let fitted_picture = fitted(picture, width, height);
      imageops::overlay(&mut canvas, &fitted_picture, i64::from(x), i64::from(y));
      let fitted_hand = fitted(hand, self.size, self.size);
      imageops::overlay(&mut canvas, &fitted_hand, 0, 0);
      if self.encoder.is_none() {
         let mut encoder = GifEncoder::new_with_speed(Shared(Rc::clone(&self.bytes)), 10);
         encoder.set_repeat(Repeat::Infinite).map_err(|err| err.to_string())?;
         self.encoder = Some(encoder);
      }
      let encoder = self.encoder.as_mut().ok_or("no encoder")?;
      encoder
         .encode_frame(Frame::from_parts(canvas, 0, 0, self.delay))
         .map_err(|err| format!("making the GIF failed ({err})"))
   }

   /// The finished GIF: its bytes and its size.
   pub fn finish(mut self) -> Result<(Vec<u8>, u32, u32), String> {
      if self.at == 0 {
         return Err("no pictures".to_owned());
      }
      // Dropping the encoder writes the GIF's end.
      drop(self.encoder.take());
      let bytes = std::mem::take(&mut *self.bytes.borrow_mut());
      Ok((bytes, self.size, self.size))
   }
}

/// One whole petpet GIF at once, for tests.
#[cfg(not(target_family = "wasm"))]
pub fn make(
   picture: &[u8],
   hands: &[Vec<u8>],
   size: u32,
   delay_ms: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
   let picture = decode(picture, "the picture")?;
   let mut maker = Maker::new(size, delay_ms);
   for (at, hand) in hands.iter().enumerate() {
      let hand = decode(hand, &format!("hand picture {}", at + 1))?;
      maker.push(&picture, &hand)?;
   }
   maker.finish()
}

#[cfg(test)]
mod tests {
   use super::*;
   use std::io::Cursor;

   fn png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
      let image: RgbaImage = ImageBuffer::from_pixel(width, height, Rgba(pixel));
      let mut bytes = Vec::new();
      image
         .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
         .expect("a PNG encoder");
      bytes
   }

   #[test]
   fn makes_a_looping_gif_of_every_frame() {
      let picture = png(40, 30, [200, 30, 30, 255]);
      let hands: Vec<Vec<u8>> = (0..logic::FRAMES).map(|_| png(20, 20, [0, 0, 0, 0])).collect();
      let (bytes, width, height) = make(&picture, &hands, 32, 50).expect("a GIF");
      assert_eq!((width, height), (32, 32));
      assert!(bytes.starts_with(b"GIF"), "not a GIF: {bytes:02x?}");
      // More than one frame: the bytes hold a frame separator per picture.
      assert!(bytes.windows(1).filter(|w| **w == 0x21).count() >= logic::FRAMES);
   }

   #[test]
   fn refuses_what_it_cannot_read() {
      assert!(make(b"not a picture", &[png(4, 4, [0; 4])], 16, 20).is_err());
      assert!(make(&png(4, 4, [0; 4]), &[], 16, 20).is_err());
   }
}
