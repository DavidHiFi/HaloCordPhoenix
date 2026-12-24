#[cfg(test)]
#[path = "../../../crates/hcs-logic/src/stickers.rs"]
mod hcs_logic;

use hcs_logic::StickerFormat;

#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped"
)]
pub fn picture_size(size: f64) -> Option<u32> {
   (size.is_finite() && size >= 1.0).then(|| size.ceil().min(4096.0) as u32)
}

pub fn sticker_link(id: u64, kind: StickerFormat, size: Option<u32>) -> String {
   match (kind, size) {
      (StickerFormat::Lottie, _) => {
         return format!("https://cdn.discordapp.com/stickers/{id}.json");
      }
      (StickerFormat::Png | StickerFormat::Apng, None) => {
         return format!("https://cdn.discordapp.com/stickers/{id}.png");
      }
      _ => {}
   }
   let mut url = hcs_logic::sticker_url(id, kind, size);
   if size.is_some() {
      url.push_str("&lossless=true&animated=true");
   }
   url
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sized_picture_links_keep_animation_and_use_lossless_media() {
      for (kind, ext) in [
         (StickerFormat::Png, "png"),
         (StickerFormat::Apng, "png"),
         (StickerFormat::Gif, "gif"),
      ] {
         assert_eq!(
            sticker_link(42, kind, Some(320)),
            format!(
               "https://media.discordapp.net/stickers/42.{ext}?size=512&lossless=true&animated=true"
            ),
         );
      }
   }

   #[test]
   fn plain_picture_links_and_lottie_keep_their_canonical_urls() {
      for kind in [StickerFormat::Png, StickerFormat::Apng] {
         assert_eq!(
            sticker_link(42, kind, None),
            "https://cdn.discordapp.com/stickers/42.png"
         );
      }
      assert_eq!(
         sticker_link(42, StickerFormat::Gif, None),
         "https://media.discordapp.net/stickers/42.gif"
      );
      for size in [None, Some(512)] {
         assert_eq!(
            sticker_link(42, StickerFormat::Lottie, size),
            "https://cdn.discordapp.com/stickers/42.json"
         );
      }
   }

   #[test]
   fn configured_size_rounds_up_and_ignores_invalid_values() {
      for size in [0.0, -512.0, f64::NAN, f64::INFINITY] {
         assert_eq!(picture_size(size), None);
      }
      for (size, width) in [(1.0, 16), (512.0, 512), (512.5, 1024), (8192.0, 4096)] {
         assert_eq!(picture_size(size).map(hcs_logic::clamp_size), Some(width));
      }
   }
}
