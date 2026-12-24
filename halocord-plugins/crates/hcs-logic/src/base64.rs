//! Base64, for the services and links that carry a file inside text.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` as padded standard base64.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let [first, second, third] =
         [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
      let bits = (u32::from(first) << 16) | (u32::from(second) << 8) | u32::from(third);
      for place in 0..4 {
         if place <= chunk.len() {
            let index = (bits >> (18 - 6 * place)) & 63;
            out.push(char::from(ALPHABET[index as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// A `data:` link holding `bytes`.
#[must_use]
pub fn data_url(kind: &str, bytes: &[u8]) -> String {
   format!("data:{kind};base64,{}", encode(bytes))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn matches_known_values() {
      let pairs: [(&[u8], &str); 5] =
         [(b"", ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"\xff\xfe", "//4=")];
      for (bytes, text) in pairs {
         assert_eq!(encode(bytes), text);
      }
      assert_eq!(data_url("image/png", b"foo"), "data:image/png;base64,Zm9v");
   }
}
