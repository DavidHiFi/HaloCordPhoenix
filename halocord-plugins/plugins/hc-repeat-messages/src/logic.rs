//! Builds the request that sends a message again.

/// Discord's limit for a message without Nitro, counted in UTF-16 units.
pub const LIMIT: usize = 2000;

pub fn length(text: &str) -> usize {
   text.encode_utf16().count()
}

/// The text to send: the message, then a list of its files when there are any.
pub fn content(text: &str, files: &[(String, String)]) -> String {
   let mut out = text.to_owned();
   if !files.is_empty() {
      out.push_str("\nAttachments:");
      for (name, url) in files {
         out.push_str(&format!("\n - {name} ({url})"));
      }
   }
   out
}

fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// Where a repeat replies, and whether the reply pings.
pub struct Reply {
   pub channel: u64,
   pub message: u64,
   pub ping:    bool,
}

/// The JSON body for `POST /channels/{id}/messages`. Mentions in the copy never ping.
pub fn body(text: &str, stickers: &[u64], reply: Option<&Reply>) -> String {
   let mut out = format!("{{\"content\":{}", quote(text));
   let ping = reply.is_some_and(|reply| reply.ping);
   out.push_str(&format!(
      ",\"allowed_mentions\":{{\"parse\":[],\"replied_user\":{ping}}}"
   ));
   if let Some(reply) = reply {
      out.push_str(&format!(
         ",\"message_reference\":{{\"channel_id\":\"{}\",\"message_id\":\"{}\",\"fail_if_not_exists\":false}}",
         reply.channel, reply.message
      ));
   }
   if !stickers.is_empty() {
      let ids = stickers.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>().join(",");
      out.push_str(&format!(",\"sticker_ids\":[{ids}]"));
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lists_files() {
      let files = vec![("a.png".to_owned(), "https://x/a.png".to_owned())];
      assert_eq!(content("hi", &files), "hi\nAttachments:\n - a.png (https://x/a.png)");
      assert_eq!(content("hi", &[]), "hi");
   }

   #[test]
   fn plain_body_never_pings() {
      assert_eq!(
         body("say \"hi\"\n", &[], None),
         r#"{"content":"say \"hi\"\n","allowed_mentions":{"parse":[],"replied_user":false}}"#
      );
   }

   #[test]
   fn reply_and_stickers() {
      let reply = Reply { channel: 1, message: 2, ping: true };
      assert_eq!(
         body("", &[9], Some(&reply)),
         r#"{"content":"","allowed_mentions":{"parse":[],"replied_user":true},"message_reference":{"channel_id":"1","message_id":"2","fail_if_not_exists":false},"sticker_ids":["9"]}"#
      );
   }

   #[test]
   fn counts_utf16() {
      assert_eq!(length("😀a"), 3);
   }
}
