//! Turning pictures into one looping GIF, one picture at a time, so the plugin can let Sunbird
//! breathe between steps (Sunbird stops async plugin code that runs 5 s of CPU without waiting).
//! Plain `image` code with no Sunbird calls, so a host build can test it.

use std::{
   cell::RefCell,
   io::{
      Cursor,
      Write,
   },
   rc::Rc,
};

use image::{
   AnimationDecoder,
   Delay,
   Frame,
   Frames,
   ImageBuffer,
   Rgba,
   RgbaImage,
   codecs::{
      gif::{
         GifDecoder,
         GifEncoder,
         Repeat,
      },
      webp::WebPDecoder,
   },
   imageops::{
      self,
      FilterType,
   },
};

/// The size a `width` by `height` picture is drawn at, no wider than `wide` and no taller than
/// `tall`, its shape kept.
#[must_use]
pub fn fit(width: u32, height: u32, wide: u32, tall: u32) -> (u32, u32) {
   let (width, height, wide, tall) = (width.max(1), height.max(1), wide.max(1), tall.max(1));
   if width <= wide && height <= tall {
      return (width, height);
   }
   let (width, height) = (u64::from(width), u64::from(height));
   let (wide, tall) = (u64::from(wide), u64::from(tall));
   // Scale by the tighter side: width * wide / width against height * tall / height.
   let (w, h) = if width * tall >= height * wide {
      (wide, (height * wide / width).max(1))
   } else {
      ((width * tall / height).max(1), tall)
   };
   (u32::try_from(w).unwrap_or(u32::MAX), u32::try_from(h).unwrap_or(u32::MAX))
}

/// `picture` fitted inside `width` by `height`, centred on a clear background.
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
   // Shrinking averages areas, which is fast on big photos; growing smooths.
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

/// Reads picture `at` (counted from 0) from its file's bytes.
pub fn decode(bytes: &[u8], at: usize) -> Result<RgbaImage, String> {
   image::load_from_memory(bytes)
      .map(|picture| picture.to_rgba8())
      .map_err(|err| format!("picture {} isn't one I can read ({err})", at + 1))
}

/// The most frames taken from a moving picture.
pub const MOST_FRAMES: usize = 200;

/// A file's frames, read one at a time.
pub struct Moving {
   frames: Frames<'static>,
}

impl Moving {
   /// Opens a GIF, WebP, PNG or JPEG. A still picture has one frame.
   pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
      let unreadable = |err: image::ImageError| format!("the picture isn't one I can read ({err})");
      if bytes.starts_with(b"GIF8") {
         let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(unreadable)?;
         return Ok(Self { frames: decoder.into_frames() });
      }
      if bytes.get(4..8) == Some(b"ftyp") || bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
         return Err("that's a video, and a plugin can't read videos".to_owned());
      }
      if bytes.starts_with(b"RIFF") {
         let decoder = WebPDecoder::new(Cursor::new(bytes.as_slice())).map_err(unreadable)?;
         if decoder.has_animation() {
            drop(decoder);
            let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(unreadable)?;
            return Ok(Self { frames: decoder.into_frames() });
         }
      }
      let picture = image::load_from_memory(&bytes).map_err(unreadable)?.to_rgba8();
      let still = Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(33, 1));
      Ok(Self { frames: Frames::new(Box::new(std::iter::once(Ok(still)))) })
   }

   /// The size of the picture in `bytes`.
   pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
      image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
   }

   /// The next frame stretched to `width` by `height`, and how long it shows.
   pub fn next(&mut self, width: u32, height: u32) -> Option<Result<(RgbaImage, Delay), String>> {
      let frame = match self.frames.next()? {
         Ok(frame) => frame,
         Err(err) => return Some(Err(format!("a frame couldn't be read ({err})"))),
      };
      let (numerator, denominator) = frame.delay().numer_denom_ms();
      // Browsers and Discord show a frame with next to no delay for a tenth of a second.
      let delay = if numerator / denominator.max(1) < 11 {
         Delay::from_numer_denom_ms(100, 1)
      } else {
         frame.delay()
      };
      Some(Ok((stretched(frame.into_buffer(), width, height), delay)))
   }
}

/// `picture` at exactly `width` by `height`.
fn stretched(picture: RgbaImage, width: u32, height: u32) -> RgbaImage {
   if picture.dimensions() == (width, height) {
      picture
   } else if width <= picture.width() && height <= picture.height() {
      imageops::thumbnail(&picture, width, height)
   } else {
      imageops::resize(&picture, width, height, FilterType::Triangle)
   }
}

/// A looping GIF being made, a picture at a time.
pub struct Maker {
   bytes:   Rc<RefCell<Vec<u8>>>,
   encoder: Option<GifEncoder<Shared>>,
   size:    Option<(u32, u32)>,
   most:    u32,
   tall:    u32,
   delay:   Delay,
}

impl Maker {
   /// A GIF no wider than `most` and no taller than `tall` pixels, each picture shown `delay_ms`.
   #[must_use]
   pub fn new(most: u32, tall: u32, delay_ms: u32) -> Self {
      Self {
         bytes:   Rc::new(RefCell::new(Vec::new())),
         encoder: None,
         size:    None,
         most:    most.max(16),
         tall:    tall.max(16),
         delay:   Delay::from_numer_denom_ms(delay_ms.max(20), 1),
      }
   }

   /// Adds `picture` as the next frame. The first sets the size.
   pub fn push(&mut self, picture: &RgbaImage) -> Result<(), String> {
      let (width, height) = *self.size.get_or_insert_with(|| fit(picture.width(), picture.height(), self.most, self.tall));
      let frame = fitted(picture, width, height);
      if self.encoder.is_none() {
         let mut encoder = GifEncoder::new_with_speed(Shared(Rc::clone(&self.bytes)), 10);
         encoder.set_repeat(Repeat::Infinite).map_err(|err| err.to_string())?;
         self.encoder = Some(encoder);
      }
      let encoder = self.encoder.as_mut().ok_or("no encoder")?;
      encoder
         .encode_frame(Frame::from_parts(frame, 0, 0, self.delay))
         .map_err(|err| format!("making the GIF failed ({err})"))
   }

   /// Adds `picture` as the next frame, shown for `delay`. Every picture must be the first's size.
   pub fn push_for(&mut self, picture: &RgbaImage, delay: Delay) -> Result<(), String> {
      self.delay = delay;
      self.push(picture)
   }

   /// The finished GIF: its bytes, width and height.
   pub fn finish(mut self) -> Result<(Vec<u8>, u32, u32), String> {
      let (width, height) = self.size.ok_or("no pictures")?;
      // Dropping the encoder writes the GIF's end.
      drop(self.encoder.take());
      let bytes = std::mem::take(&mut *self.bytes.borrow_mut());
      Ok((bytes, width, height))
   }
}

/// One looping GIF of `pictures` (each a file's bytes) at once, for tests.
#[cfg(not(target_family = "wasm"))]
pub fn make(pictures: &[Vec<u8>], most: u32, tall: u32, delay_ms: u32) -> Result<(Vec<u8>, u32, u32), String> {
   let mut maker = Maker::new(most, tall, delay_ms);
   for (at, bytes) in pictures.iter().enumerate() {
      maker.push(&decode(bytes, at)?)?;
   }
   maker.finish()
}
