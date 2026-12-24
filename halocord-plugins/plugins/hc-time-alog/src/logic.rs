//! Timing and request bodies for deleting your own messages after a delay.

/// Discord's "suppress notifications" message flag.
pub const SUPPRESS_NOTIFICATIONS: u32 = 1 << 12;

/// What stands in for a deleted message when the marker is used.
pub const MARKER: &str = "ₓ";

/// Seconds from the setting, kept between 1 and an hour, as milliseconds.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
pub fn delay_ms(seconds: f64) -> u32 {
   let seconds = if seconds.is_finite() { seconds } else { 5.0 };
   (seconds.clamp(1.0, 3600.0) * 1000.0).round() as u32
}

pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// The stand-in sent with the deleted message's id as its nonce, so loggers
/// that match by nonce log the stand-in, not the original.
pub fn marker_body(original: u64) -> String {
   format!(
      "{{\"content\":{},\"nonce\":\"{original}\",\"flags\":{SUPPRESS_NOTIFICATIONS},\"tts\":false}}",
      quote(MARKER)
   )
}

/// Splits a sleep longer than the host allows into steps.
pub fn steps(total: u32, step: u32) -> Vec<u32> {
   let mut left = total;
   let mut out = Vec::new();
   while left > 0 {
      let next = left.min(step);
      out.push(next);
      left -= next;
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn delays() {
      assert_eq!(delay_ms(5.0), 5000);
      assert_eq!(delay_ms(0.2), 1000);
      assert_eq!(delay_ms(99_999.0), 3_600_000);
      assert_eq!(delay_ms(f64::NAN), 5000);
      assert_eq!(steps(2500, 1000), [1000, 1000, 500]);
   }

   #[test]
   fn marker() {
      assert_eq!(marker_body(7), r#"{"content":"ₓ","nonce":"7","flags":4096,"tts":false}"#);
   }
}
