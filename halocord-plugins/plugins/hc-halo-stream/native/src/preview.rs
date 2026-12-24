//! StreamEnhancer's custom preview: Halo's picture as the `data:` URI Discord's preview upload
//! carries, scaled to fit 1280 by 720 as Yapfast's was.
//!
//! Every picture is decoded and made a JPEG again: a JPEG at quality 92 (it looks the same), any
//! other picture at 85 as Yapfast made them. Yapfast sent a JPEG as it was, but the decoder here
//! fills damaged JPEG data with grey instead of failing, so passing a file through could upload a
//! broken picture in place of the stream's own still. A picture that doesn't decode leaves the
//! stream's own still.

use std::{
   io::Cursor,
   path::{
      Path,
      PathBuf,
   },
};

use base64::Engine as _;
use image::{
   ImageReader,
   Limits,
   codecs::jpeg::JpegEncoder,
   imageops::FilterType,
};

/// The preview's largest size, as StreamEnhancer uploaded it.
pub const MOST_WIDTH: u32 = 1280;
pub const MOST_HEIGHT: u32 = 720;
/// The JPEG quality a JPEG is made again at.
pub const JPEG_QUALITY: u8 = 92;
/// The JPEG quality any other picture is made at, as Yapfast's.
pub const QUALITY: u8 = 85;
/// A picture file larger than this is refused: a preview is a few hundred KB.
pub const MOST_FILE_BYTES: u64 = 32 << 20;
/// The decoder's memory cap, so a huge or hostile picture fails instead of filling memory.
const MOST_DECODE_BYTES: u64 = 512 << 20;
/// Linux's `O_NONBLOCK`: opening a FIFO with no writer returns at once instead of waiting.
const O_NONBLOCK: i32 = 0o4000;

/// What was made, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
   /// `data:image/jpeg;base64,...`
   pub uri:   String,
   /// Width and height of what is sent.
   pub size:  (u32, u32),
   /// The JPEG's bytes.
   pub bytes: usize,
}

/// `path` with a leading `~/` as `home`.
#[must_use]
pub fn expand(path: &str, home: Option<&Path>) -> PathBuf {
   match (path.strip_prefix("~/"), home) {
      (Some(rest), Some(home)) => home.join(rest),
      _ => PathBuf::from(path),
   }
}

/// Reads and converts the picture at `path`.
///
/// # Errors
///
/// When the file can't be read, isn't a regular file, is too large, or isn't a picture.
pub fn from_file(path: &Path) -> Result<Made, String> {
   use std::{
      io::Read as _,
      os::unix::fs::OpenOptionsExt as _,
   };
   let cant = |err: std::io::Error| format!("could not read {}: {err}", path.display());
   // Non-blocking, so a FIFO or device named here can't hold the plugin; only a regular file,
   // checked on the opened descriptor, is read (where non-blocking changes nothing).
   let file = std::fs::OpenOptions::new()
      .read(true)
      .custom_flags(O_NONBLOCK)
      .open(path)
      .map_err(cant)?;
   if !file.metadata().map_err(cant)?.is_file() {
      return Err(format!("{} is not a file", path.display()));
   }
   // One open, one bounded read: a file swapped or grown after the check can't be read past the
   // limit.
   let mut bytes = Vec::new();
   file.take(MOST_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(cant)?;
   if bytes.len() as u64 > MOST_FILE_BYTES {
      return Err(format!("{} is larger than {} MB", path.display(), MOST_FILE_BYTES >> 20));
   }
   from_bytes(&bytes)
}

/// [`from_file`]'s work, for a picture already read.
///
/// # Errors
///
/// When the bytes are no picture the decoder reads.
pub fn from_bytes(bytes: &[u8]) -> Result<Made, String> {
   let mut reader = ImageReader::new(Cursor::new(bytes))
      .with_guessed_format()
      .map_err(|err| format!("not a picture: {err}"))?;
   let mut limits = Limits::default();
   limits.max_alloc = Some(MOST_DECODE_BYTES);
   limits.max_image_width = Some(16_384);
   limits.max_image_height = Some(16_384);
   reader.limits(limits);
   let picture = reader.decode().map_err(|err| format!("not a picture: {err}"))?;
   let picture = if picture.width() > MOST_WIDTH || picture.height() > MOST_HEIGHT {
      picture.resize(MOST_WIDTH, MOST_HEIGHT, FilterType::Triangle)
   } else {
      picture
   };
   let rgb = picture.to_rgb8();
   let quality = if is_jpeg(bytes) { JPEG_QUALITY } else { QUALITY };
   let mut jpeg = Vec::new();
   JpegEncoder::new_with_quality(&mut jpeg, quality)
      .encode_image(&rgb)
      .map_err(|err| format!("could not make a JPEG: {err}"))?;
   Ok(Made {
      uri:   data_uri(&jpeg),
      size:  (rgb.width(), rgb.height()),
      bytes: jpeg.len(),
   })
}

/// Whether `bytes` start as a JPEG does.
#[must_use]
pub fn is_jpeg(bytes: &[u8]) -> bool {
   bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

fn data_uri(jpeg: &[u8]) -> String {
   format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn png(width: u32, height: u32) -> Vec<u8> {
      let mut png = Vec::new();
      image::RgbImage::from_pixel(width, height, image::Rgb([200, 10, 10]))
         .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
         .expect("png");
      png
   }

   fn jpeg(width: u32, height: u32) -> Vec<u8> {
      let mut jpeg = Vec::new();
      JpegEncoder::new_with_quality(&mut jpeg, 80)
         .encode_image(&image::RgbImage::from_pixel(width, height, image::Rgb([10, 200, 10])))
         .expect("jpeg");
      jpeg
   }

   fn decoded(made: &Made) -> image::DynamicImage {
      let b64 = made.uri.strip_prefix("data:image/jpeg;base64,").expect("prefix");
      let jpeg = base64::engine::general_purpose::STANDARD.decode(b64).expect("base64");
      assert!(is_jpeg(&jpeg));
      image::load_from_memory(&jpeg).expect("decodes")
   }

   /// A temporary folder for one test.
   fn scratch(name: &str) -> PathBuf {
      let dir = std::env::temp_dir().join(format!("hc-halo-stream-{name}-{}", std::process::id()));
      std::fs::create_dir_all(&dir).expect("dir");
      dir
   }

   #[test]
   fn a_jpeg_is_made_again_at_its_size() {
      let made = from_bytes(&jpeg(1280, 720)).expect("made");
      assert_eq!(made.size, (1280, 720));
      assert_eq!(decoded(&made).width(), 1280);
   }

   #[test]
   fn a_broken_jpeg_never_goes_as_it_is() {
      assert!(from_bytes(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).is_err());
      let mut cut = jpeg(640, 360);
      cut.truncate(cut.len() / 3);
      // The decoder fills what's missing; what goes is a whole JPEG made from it.
      if let Ok(made) = from_bytes(&cut) {
         assert_eq!(decoded(&made).width(), 640);
      }
   }

   #[test]
   fn a_large_jpeg_is_scaled() {
      assert_eq!(from_bytes(&jpeg(1920, 1080)).expect("made").size, (1280, 720));
   }

   #[test]
   fn a_large_png_is_scaled_to_fit_1280_by_720() {
      let made = from_bytes(&png(2560, 1440)).expect("made");
      assert_eq!(made.size, (1280, 720));
      let picture = decoded(&made);
      assert_eq!((picture.width(), picture.height()), (1280, 720));
   }

   #[test]
   fn a_tall_picture_keeps_its_shape() {
      assert_eq!(from_bytes(&png(1000, 2000)).expect("made").size, (360, 720));
   }

   #[test]
   fn a_small_picture_keeps_its_size() {
      let made = from_bytes(&png(640, 360)).expect("made");
      assert_eq!(made.size, (640, 360));
      assert_eq!(decoded(&made).width(), 640);
   }

   #[test]
   fn not_a_picture_is_an_error() {
      assert!(from_bytes(b"hello").is_err());
      assert!(from_bytes(&[]).is_err());
   }

   #[test]
   fn a_missing_file_or_a_folder_is_an_error() {
      let err = from_file(Path::new("/nonexistent/hc-halo-stream.jpg")).expect_err("missing");
      assert!(err.contains("could not read"), "{err}");
      assert!(from_file(Path::new("/tmp")).is_err());
   }

   #[test]
   fn a_file_over_the_limit_is_refused() {
      let dir = scratch("big");
      let path = dir.join("big.jpg");
      std::fs::File::create(&path).expect("file").set_len(MOST_FILE_BYTES + 1).expect("len");
      let err = from_file(&path).expect_err("too large");
      assert!(err.contains("larger than"), "{err}");
      std::fs::remove_dir_all(&dir).expect("cleanup");
   }

   #[test]
   fn a_fifo_returns_at_once() {
      let dir = scratch("fifo");
      let path = dir.join("pipe.jpg");
      let made = std::process::Command::new("mkfifo").arg(&path).status();
      if made.is_ok_and(|status| status.success()) {
         // Without a writer, a blocking open would wait here forever.
         let err = from_file(&path).expect_err("a fifo");
         assert!(err.contains("not a file"), "{err}");
      }
      std::fs::remove_dir_all(&dir).expect("cleanup");
   }

   #[test]
   fn a_home_path_expands() {
      let home = Path::new("/srv/someone");
      assert_eq!(expand("~/a.jpg", Some(home)), home.join("a.jpg"));
      assert_eq!(expand("/tmp/a.jpg", Some(home)), PathBuf::from("/tmp/a.jpg"));
      assert_eq!(expand("~/a.jpg", None), PathBuf::from("~/a.jpg"));
   }
}
