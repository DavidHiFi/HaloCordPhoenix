//! Turns a downloaded picture into the data link Discord's profile update takes.

/// Discord refuses profile pictures over about 10 MB.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         if index <= chunk.len() {
            out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// The picture's type from its first bytes. Discord takes PNG, JPEG, GIF and WebP.
#[must_use]
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
   if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
      Some("image/png")
   } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
      Some("image/jpeg")
   } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
      Some("image/gif")
   } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
      Some("image/webp")
   } else {
      None
   }
}

/// Why the picture can't be used, or the JSON body that sets it as `field`.
pub fn body(field: &str, bytes: &[u8]) -> Result<String, String> {
   if bytes.len() > MAX_BYTES {
      return Err(format!("It's {} MB, and Discord takes up to 10 MB", bytes.len().div_ceil(1024 * 1024)));
   }
   let kind = sniff(bytes).ok_or_else(|| "Discord only takes PNG, JPEG, GIF or WebP pictures".to_owned())?;
   Ok(format!(r#"{{"{field}":"data:{kind};base64,{}"}}"#, base64(bytes)))
}

/// Discord's error message from a refused update, if it gave one.
#[must_use]
pub fn reason(body: &str) -> Option<String> {
   let start = body.find("\"message\"")? + 9;
   let tail = body[start..].trim_start_matches([' ', ':']).strip_prefix('"')?;
   let end = tail.find('"')?;
   Some(tail[..end].to_owned()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn encodes() {
      assert_eq!(base64(b""), "");
      assert_eq!(base64(b"f"), "Zg==");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
   }

   #[test]
   fn sniffs_and_builds() {
      let png = b"\x89PNG\r\n\x1a\nrest";
      assert_eq!(sniff(png), Some("image/png"));
      assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
      assert_eq!(sniff(b"<html>"), None);
      let built = body("avatar", png).unwrap();
      assert_eq!(built, r#"{"avatar":"data:image/png;base64,iVBORw0KGgpyZXN0"}"#);
      assert!(body("banner", b"<html>").is_err());
      assert!(body("avatar", &vec![0; MAX_BYTES + 1]).unwrap_err().contains("11 MB"));
   }

   #[test]
   fn reads_reason() {
      assert_eq!(reason(r#"{"message": "You are changing your avatar too fast", "code": 50035}"#).as_deref(), Some("You are changing your avatar too fast"));
      assert_eq!(reason("{}"), None);
   }
}
