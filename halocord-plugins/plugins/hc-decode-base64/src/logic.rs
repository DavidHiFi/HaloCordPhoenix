//! Finding and decoding base64 in message text.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Most decoded pieces kept from one message.
pub const MOST_PIECES: usize = 20;

fn is_b64(byte: u8) -> bool {
   byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

fn is_word(byte: u8) -> bool {
   byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Runs of four or more base64 letters that stand as words, with their `=` padding, like the
/// original's `\b[A-Za-z0-9+/]{4,}(==|=)?\b`.
pub fn candidates(text: &str) -> Vec<&str> {
   let bytes = text.as_bytes();
   let mut found = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      if !is_b64(bytes[at]) || (at > 0 && is_word(bytes[at - 1]) && is_word(bytes[at])) {
         at += 1;
         continue;
      }
      let start = at;
      while at < bytes.len() && is_b64(bytes[at]) {
         at += 1;
      }
      let mut end = at;
      while end < bytes.len() && end - at < 2 && bytes[end] == b'=' {
         end += 1;
      }
      if at - start >= 4 {
         found.push(&text[start..end]);
      }
      at = end.max(at);
   }
   found
}

/// As JavaScript's `atob`, without whitespace: `None` for a length it refuses.
pub fn decode(text: &str) -> Option<Vec<u8>> {
   let mut body = text.as_bytes();
   if body.len() % 4 == 0 {
      for _ in 0..2 {
         if let [rest @ .., b'='] = body {
            body = rest;
         }
      }
   }
   if body.len() % 4 == 1 || body.contains(&b'=') {
      return None;
   }
   let mut out = Vec::with_capacity(body.len() * 3 / 4);
   let mut bits = 0u32;
   let mut count = 0;
   for &byte in body {
      let value = ALPHABET.iter().position(|&letter| letter == byte)? as u32;
      bits = (bits << 6) | value;
      count += 6;
      if count >= 8 {
         count -= 8;
         out.push((bits >> count) as u8);
         bits &= (1 << count) - 1;
      }
   }
   Some(out)
}

/// Every candidate that decodes to UTF-8 text. With `printable`, text holding control
/// characters other than line breaks and tabs is left out too.
pub fn decoded(text: &str, printable: bool) -> Vec<String> {
   candidates(text)
      .into_iter()
      .filter_map(decode)
      .filter_map(|bytes| String::from_utf8(bytes).ok())
      .filter(|text| !text.is_empty())
      .filter(|text| !printable || text.chars().all(|char| !char.is_control() || matches!(char, '\n' | '\r' | '\t')))
      .take(MOST_PIECES)
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_words() {
      assert_eq!(candidates("see aGVsbG8= and SGk/"), ["aGVsbG8=", "SGk/"]);
      assert_eq!(candidates("abc x"), Vec::<&str>::new());
      assert_eq!(candidates("dGVzdA==!"), ["dGVzdA=="]);
   }

   #[test]
   fn decodes_like_atob() {
      assert_eq!(decode("aGVsbG8="), Some(b"hello".to_vec()));
      assert_eq!(decode("aGVsbG8"), Some(b"hello".to_vec()));
      assert_eq!(decode("dGVzdA=="), Some(b"test".to_vec()));
      assert_eq!(decode("abcde"), None);
      assert_eq!(decode("ab=c"), None);
   }

   #[test]
   fn keeps_only_text() {
      assert_eq!(decoded("hi aGVsbG8gd29ybGQ= test", true), ["hello world"]);
      assert_eq!(decoded("w6l0w6k=", true), ["été"]);
      assert!(decoded("AAECAw==", true).is_empty());
      assert_eq!(decoded("AAECAw==", false).len(), 1);
   }
}
