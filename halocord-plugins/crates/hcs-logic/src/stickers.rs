/// A sticker's file kind, as Discord stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerFormat {
   Png,
   Apng,
   Lottie,
   Gif,
}

/// The link to a sticker's picture. `size` asks Discord's media server for
/// that many pixels across; Lottie stickers are animation files with no size.
#[must_use]
pub fn sticker_url(id: u64, format: StickerFormat, size: Option<u32>) -> String {
   let (host, ext) = match format {
      StickerFormat::Png | StickerFormat::Apng => ("media.discordapp.net", "png"),
      StickerFormat::Gif => ("media.discordapp.net", "gif"),
      StickerFormat::Lottie => ("discord.com", "json"),
   };
   let base = format!("https://{host}/stickers/{id}.{ext}");
   match (format, size) {
      (StickerFormat::Lottie, _) | (_, None) => base,
      (_, Some(size)) => format!("{base}?size={}", clamp_size(size)),
   }
}

/// Discord's media server serves powers of two from 16 to 4096.
#[must_use]
pub fn clamp_size(size: u32) -> u32 {
   size.clamp(16, 4096).next_power_of_two().min(4096)
}
