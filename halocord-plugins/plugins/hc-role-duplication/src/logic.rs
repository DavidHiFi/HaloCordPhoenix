//! Pure helpers for Role Duplication, kept apart so they can be tested without the host.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         if i <= chunk.len() {
            out.push(ALPHABET[(n >> shift) as usize & 63] as char);
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// A JSON string literal for `text`.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The name the copy gets: `wanted` when given, else the original with `suffix`.
pub fn copy_name(original: &str, wanted: Option<&str>, suffix: &str) -> String {
   let name = match wanted.map(str::trim).filter(|name| !name.is_empty()) {
      Some(name) => name.to_owned(),
      None => format!("{original}{suffix}"),
   };
   name.chars().take(100).collect()
}

/// A server id typed by hand, or `None` when it is not a number.
pub fn server_id(text: &str) -> Option<u64> {
   text.trim().parse().ok().filter(|id| *id > 0)
}

/// The address of a role's icon picture.
pub fn icon_url(role: u64, icon: &str) -> String {
   format!("https://cdn.discordapp.com/role-icons/{role}/{icon}.png?size=256")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn base64_matches_the_standard() {
      assert_eq!(base64(b""), "");
      assert_eq!(base64(b"f"), "Zg==");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
   }

   #[test]
   fn names_the_copy() {
      assert_eq!(copy_name("Mods", None, " (copy)"), "Mods (copy)");
      assert_eq!(copy_name("Mods", Some("  "), ""), "Mods");
      assert_eq!(copy_name("Mods", Some("Helpers"), " (copy)"), "Helpers");
      assert_eq!(copy_name(&"x".repeat(120), None, "").len(), 100);
   }

   #[test]
   fn reads_server_ids() {
      assert_eq!(server_id(" 123 "), Some(123));
      assert_eq!(server_id("abc"), None);
      assert_eq!(server_id("0"), None);
   }

   #[test]
   fn quotes_json() {
      assert_eq!(quote("a\"b"), r#""a\"b""#);
   }
}
