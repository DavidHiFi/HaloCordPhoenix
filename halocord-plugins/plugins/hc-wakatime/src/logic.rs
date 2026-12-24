//! Pure helpers for Wakatime, kept apart so they can be tested without the host.

pub const URL: &str = "https://api.wakatime.com/api/v1/users/current/heartbeats";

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

/// Whether `key` looks like a WakaTime key: `waka_` then letters, digits, `_` or `-`.
pub fn valid_key(key: &str) -> bool {
   let Some(rest) = key.strip_prefix("waka_") else {
      return false;
   };
   (1..=200).contains(&rest.len())
      && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A machine or project name made safe to send: one line, at most 200 characters.
pub fn clean_name(name: &str, fallback: &str) -> String {
   let name: String =
      name.chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim().to_owned();
   if name.is_empty() { fallback.to_owned() } else { name }
}

/// The header WakaTime signs in with, from the key.
pub fn authorization(key: &str) -> String {
   format!("Basic {}", base64(format!("{key}:").as_bytes()))
}

/// One heartbeat, `millis` since the Unix epoch.
pub fn body(millis: u64, project: &str) -> String {
   format!(
      "{{\"time\":{}.{:03},\"entity\":\"Discord\",\"type\":\"app\",\"category\":\"communicating\",\
       \"project\":{},\"plugin\":\"halocord-sunbird/wakatime\"}}",
      millis / 1000,
      millis % 1000,
      quote(project),
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keys_and_names() {
      assert!(valid_key("waka_12ab-cd_EF"));
      assert!(!valid_key("waka_"));
      assert!(!valid_key("abc"));
      assert!(!valid_key("waka_a b"));
      assert_eq!(clean_name(" My\nPC ", "x"), "MyPC");
      assert_eq!(clean_name("  ", "Discord"), "Discord");
      assert_eq!(authorization("waka_x"), "Basic d2FrYV94Og==");
   }

   #[test]
   fn heartbeat_body() {
      assert_eq!(
         body(1_700_000_000_123, "Dis\"cord"),
         "{\"time\":1700000000.123,\"entity\":\"Discord\",\"type\":\"app\",\"category\":\
          \"communicating\",\"project\":\"Dis\\\"cord\",\"plugin\":\"halocord-sunbird/wakatime\"}"
      );
   }
}
