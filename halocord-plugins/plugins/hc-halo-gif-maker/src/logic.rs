//! GIF maker's logic: the subcommands' names and the JSON Discord's upload and send take.

/// The fewest and most pictures one GIF takes, one subcommand each.
pub const FEWEST: u32 = 2;
pub const MOST: u32 = 10;

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", letter as u32)),
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The body of `POST /channels/{id}/attachments` for one file.
#[must_use]
pub fn upload_request(filename: &str, size: usize) -> String {
   format!("{{\"files\":[{{\"id\":\"0\",\"filename\":{},\"file_size\":{size}}}]}}", quoted(filename))
}

/// The body of `POST /channels/{id}/messages` with the uploaded file and `text`.
#[must_use]
pub fn message_body(text: &str, filename: &str, uploaded_filename: &str, nonce: u64) -> String {
   format!(
      "{{\"content\":{},\"nonce\":\"{nonce}\",\"attachments\":[{{\"id\":\"0\",\"filename\":{},\
       \"uploaded_filename\":{}}}]}}",
      quoted(text),
      quoted(filename),
      quoted(uploaded_filename)
   )
}

/// The API path that throws away an upload no message took, each part of its stored name
/// percent-encoded.
#[must_use]
pub fn discard_path(uploaded_filename: &str) -> String {
   let parts: Vec<String> = uploaded_filename
      .split('/')
      .map(|part| {
         part
            .bytes()
            .map(|byte| {
               if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                  char::from(byte).to_string()
               } else {
                  format!("%{byte:02X}")
               }
            })
            .collect()
      })
      .collect();
   format!("/attachments/{}", parts.join("/"))
}

/// The number of pictures subcommand `name` takes, from its path.
#[must_use]
pub fn count(path: &[String]) -> Option<u32> {
   let count: u32 = path.first()?.parse().ok()?;
   (FEWEST..=MOST).contains(&count).then_some(count)
}

/// `bytes` as a size people read.
#[must_use]
pub fn size(bytes: usize) -> String {
   if bytes >= 1 << 20 {
      #[expect(clippy::cast_precision_loss, reason = "shown to one decimal")]
      let megabytes = bytes as f64 / f64::from(1u32 << 20);
      format!("{megabytes:.1} MB")
   } else {
      format!("{} KB", bytes.div_ceil(1024))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_bodies() {
      assert_eq!(upload_request("a.gif", 12), "{\"files\":[{\"id\":\"0\",\"filename\":\"a.gif\",\"file_size\":12}]}");
      assert_eq!(
         message_body("hi \"x\"", "a.gif", "u/1/a.gif", 9),
         "{\"content\":\"hi \\\"x\\\"\",\"nonce\":\"9\",\"attachments\":[{\"id\":\"0\",\"filename\":\"a.gif\",\
          \"uploaded_filename\":\"u/1/a.gif\"}]}"
      );
   }

   #[test]
   fn reads_counts() {
      assert_eq!(count(&["3".to_owned()]), Some(3));
      assert_eq!(count(&["1".to_owned()]), None);
      assert_eq!(count(&["11".to_owned()]), None);
      assert_eq!(count(&[]), None);
   }

   #[test]
   fn sizes() {
      assert_eq!(size(2000), "2 KB");
      assert_eq!(size(3 << 20), "3.0 MB");
   }
}
