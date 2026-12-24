//! The request body that re-sends an edited message as a new one.

pub const SUPPRESS_NOTIFICATIONS: u32 = 1 << 12;

pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// Where the original replied to, kept on the new message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
   pub channel: u64,
   pub message: u64,
}

pub fn body(content: &str, original: u64, silent: bool, reply: Option<Reply>) -> String {
   let flags = if silent { SUPPRESS_NOTIFICATIONS } else { 0 };
   let reference = reply.map_or_else(String::new, |Reply { channel, message }| {
      format!(
         concat!(
            r#","message_reference":{{"channel_id":"{}","message_id":"{}","#,
            r#""fail_if_not_exists":false}}"#
         ),
         channel, message
      )
   });
   format!(
      "{{\"content\":{},\"nonce\":\"{original}\",\"flags\":{flags},\"tts\":false{reference}}}",
      quote(content)
   )
}

/// Empty or over Discord's 4000 character cap is refused before sending.
pub fn check(content: &str) -> Result<&str, String> {
   let trimmed = content.trim();
   match trimmed.chars().count() {
      0 => Err("The new text is empty.".to_owned()),
      count if count > 4000 => Err(format!("The new text is {count} characters, over 4000.")),
      _ => Ok(trimmed),
   }
}

pub const DEFAULT_ACCENT: &str = "#ed4245";

/// A `#rrggbb` color from the setting, or the default when it is not one.
pub fn accent(setting: &str) -> String {
   let text = setting.trim();
   let hex = text.strip_prefix('#').unwrap_or(text);
   if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
      format!("#{}", hex.to_ascii_lowercase())
   } else {
      DEFAULT_ACCENT.to_owned()
   }
}

/// A pencil filled with `color`.
pub fn pencil_svg(color: &str) -> String {
   format!(
      concat!(
         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="{}" "#,
         r#"d="M3 17.25V21h3.75L17.81 9.94l-3.75-3.75L3 17.25zM20.71 7.04a1 1 0 0 0 "#,
         r#"0-1.41l-2.34-2.34a1 1 0 0 0-1.41 0l-1.83 1.83 3.75 3.75 1.83-1.83z"/></svg>"#
      ),
      accent(color)
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn bodies() {
      let plain = r#"{"content":"hi","nonce":"5","flags":4096,"tts":false}"#;
      assert_eq!(body("hi", 5, true, None), plain);
      let reply = Some(Reply { channel: 1, message: 2 });
      assert_eq!(
         body("a\"b", 5, false, reply),
         concat!(
            r#"{"content":"a\"b","nonce":"5","flags":0,"tts":false,"#,
            r#""message_reference":{"channel_id":"1","message_id":"2","fail_if_not_exists":false}}"#
         )
      );
   }

   #[test]
   fn colors() {
      assert_eq!(accent("#ABCDEF"), "#abcdef");
      assert_eq!(accent("nope"), DEFAULT_ACCENT);
      assert!(pencil_svg("123456").contains("fill=\"#123456\""));
   }

   #[test]
   fn checks() {
      assert!(check("  ").is_err());
      assert_eq!(check(" ok "), Ok("ok"));
      assert!(check(&"x".repeat(4001)).is_err());
   }
}
