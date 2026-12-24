//! Naming the files and zipping them up, as Equicord's GuildPickerDumper
//! does: one file per emoji or sticker named `<name>_<id><ext>`, packed
//! into a single zip with no compression (pictures do not shrink).

/// One file to fetch: where it lands in the zip, where it is read from,
/// and a fallback address when the first one does not serve a picture.
#[derive(Debug, PartialEq)]
pub struct Asset {
   pub file:     String,
   pub url:      String,
   pub fallback: Option<String>,
}

/// The file-name characters the original replaces with underscores.
#[must_use]
pub fn sanitize(name: &str) -> String {
   name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect()
}

/// The zip's name, `<server>-<kind>.zip` with the server name cleaned.
#[must_use]
pub fn zip_name(server: &str, kind: &str) -> String {
   format!("{}-{kind}.zip", sanitize(server))
}

/// An emoji's file and address: GIF when it moves, PNG when it does not.
#[must_use]
pub fn emoji_asset(name: &str, id: &str, animated: bool, size: u64) -> Asset {
   let ext = if animated { "gif" } else { "png" };
   Asset {
      file:     format!("{}_{id}.{ext}", sanitize(name)),
      url:      format!("https://cdn.discordapp.com/emojis/{id}.{ext}?size={size}&quality=lossless"),
      fallback: None,
   }
}

/// A sticker's file and address. Format types are 1 PNG, 2 APNG, 3 Lottie
/// JSON and 4 GIF; an APNG is fetched as PNG and falls back to GIF when
/// that does not serve a picture, like the original.
#[must_use]
pub fn sticker_asset(name: &str, id: &str, format: u64, size: u64) -> Asset {
   let ext = match format {
      1 => "png",
      2 => "apng",
      3 => "json",
      4 => "gif",
      _ => "png",
   };
   let fetched = if format == 2 { "png" } else { ext };
   Asset {
      file:     format!("{}_{id}.{ext}", sanitize(name)),
      url:      format!("https://cdn.discordapp.com/stickers/{id}.{fetched}?size={size}&lossless=true"),
      fallback: (format == 2)
         .then(|| format!("https://cdn.discordapp.com/stickers/{id}.gif?size={size}&lossless=true")),
   }
}

/// The fallback's file name: the same name with a .gif ending.
#[must_use]
pub fn as_gif(file: &str) -> String {
   let base = file.rsplit_once('.').map_or(file, |(head, _)| head);
   format!("{base}.gif")
}

/// CRC-32 of `data`, as zip files carry it.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
   let mut crc = !0u32;
   for &byte in data {
      crc ^= u32::from(byte);
      for _ in 0..8 {
         crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
      }
   }
   !crc
}

/// Packs files into a zip archive with stored (uncompressed) entries and
/// a fixed 1980-01-01 stamp, so the same files always zip the same way.
#[must_use]
pub fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
   let date = 0x21u16;
   let mut out = Vec::new();
   let mut central = Vec::new();
   for (name, body) in entries {
      let offset = u32::try_from(out.len()).unwrap_or(u32::MAX);
      let size = u32::try_from(body.len()).unwrap_or(u32::MAX);
      let crc = crc32(body);
      let name_bytes = name.as_bytes();
      out.extend_from_slice(b"PK\x03\x04");
      out.extend_from_slice(&20u16.to_le_bytes());
      out.extend_from_slice(&0x0800u16.to_le_bytes());
      out.extend_from_slice(&0u16.to_le_bytes());
      out.extend_from_slice(&0u16.to_le_bytes());
      out.extend_from_slice(&date.to_le_bytes());
      out.extend_from_slice(&crc.to_le_bytes());
      out.extend_from_slice(&size.to_le_bytes());
      out.extend_from_slice(&size.to_le_bytes());
      out.extend_from_slice(&u16::try_from(name_bytes.len()).unwrap_or(u16::MAX).to_le_bytes());
      out.extend_from_slice(&0u16.to_le_bytes());
      out.extend_from_slice(name_bytes);
      out.extend_from_slice(body);
      central.extend_from_slice(b"PK\x01\x02");
      central.extend_from_slice(&20u16.to_le_bytes());
      central.extend_from_slice(&20u16.to_le_bytes());
      central.extend_from_slice(&0x0800u16.to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&date.to_le_bytes());
      central.extend_from_slice(&crc.to_le_bytes());
      central.extend_from_slice(&size.to_le_bytes());
      central.extend_from_slice(&size.to_le_bytes());
      central.extend_from_slice(&u16::try_from(name_bytes.len()).unwrap_or(u16::MAX).to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&0u16.to_le_bytes());
      central.extend_from_slice(&0u32.to_le_bytes());
      central.extend_from_slice(&offset.to_le_bytes());
      central.extend_from_slice(name_bytes);
   }
   let central_at = u32::try_from(out.len()).unwrap_or(u32::MAX);
   out.extend_from_slice(&central);
   out.extend_from_slice(b"PK\x05\x06");
   out.extend_from_slice(&0u16.to_le_bytes());
   out.extend_from_slice(&0u16.to_le_bytes());
   out.extend_from_slice(&u16::try_from(entries.len()).unwrap_or(u16::MAX).to_le_bytes());
   out.extend_from_slice(&u16::try_from(entries.len()).unwrap_or(u16::MAX).to_le_bytes());
   out.extend_from_slice(&u32::try_from(central.len()).unwrap_or(u32::MAX).to_le_bytes());
   out.extend_from_slice(&central_at.to_le_bytes());
   out.extend_from_slice(&0u16.to_le_bytes());
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names() {
      assert_eq!(sanitize("a<b>:c\"d/e\\f|g?h*"), "a_b__c_d_e_f_g_h_");
      assert_eq!(zip_name("My Server", "emojis"), "My Server-emojis.zip");
      let emoji = emoji_asset("wave", "42", true, 512);
      assert_eq!(emoji.file, "wave_42.gif");
      assert_eq!(emoji.url, "https://cdn.discordapp.com/emojis/42.gif?size=512&quality=lossless");
      assert_eq!(emoji.fallback, None);
      let still = emoji_asset("wave", "42", false, 512);
      assert_eq!(still.file, "wave_42.png");
   }

   #[test]
   fn stickers() {
      let apng = sticker_asset("hype", "9", 2, 4096);
      assert_eq!(apng.file, "hype_9.apng");
      assert!(apng.url.contains("/stickers/9.png?size=4096&lossless=true"));
      assert_eq!(
         apng.fallback.as_deref(),
         Some("https://cdn.discordapp.com/stickers/9.gif?size=4096&lossless=true")
      );
      assert_eq!(as_gif(&apng.file), "hype_9.gif");
      let lottie = sticker_asset("hype", "9", 3, 4096);
      assert_eq!(lottie.file, "hype_9.json");
      assert_eq!(lottie.fallback, None);
   }

   #[test]
   fn zip_bytes() {
      assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
      let packed = zip(&[("a.txt".to_owned(), b"hello".to_vec()), ("b.bin".to_owned(), Vec::new())]);
      assert_eq!(&packed[0..4], b"PK\x03\x04");
      assert!(packed.windows(4).any(|w| w == b"PK\x01\x02"));
      assert_eq!(&packed[packed.len() - 22..packed.len() - 18], b"PK\x05\x06");
      assert!(packed.windows(5).any(|w| w == b"hello"));
      assert_eq!(zip(&[]).len(), 22);
   }
}
