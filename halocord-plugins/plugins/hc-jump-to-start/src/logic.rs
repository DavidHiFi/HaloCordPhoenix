//! Finding a channel's first message.

/// The API path whose answer holds the channel's first message: the one message after id 0.
#[must_use]
pub fn first_path(channel: u64) -> String {
   format!("/channels/{channel}/messages?after=0&limit=1")
}

/// The oldest of the ids Discord sent, in case it ever sends more than one.
#[must_use]
pub fn oldest(ids: &[u64]) -> Option<u64> {
   ids.iter().copied().min()
}

/// The milliseconds Discord asked to wait in a 429 answer, or a second when it said nothing.
#[must_use]
pub fn retry_after_ms(body: &str) -> u32 {
   let Some(start) = body.find("\"retry_after\"") else {
      return 1000;
   };
   let tail = body[start + 13..].trim_start_matches([' ', ':']);
   let number: String = tail.chars().take_while(|letter| letter.is_ascii_digit() || *letter == '.').collect();
   number.parse::<f64>().ok().filter(|secs| secs.is_finite() && *secs >= 0.0).map_or(1000, |secs| {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let ms = (secs * 1000.0).clamp(0.0, 60_000.0) as u32;
      ms
   })
}

/// Keys like `ctrl+home`, which need Ctrl or Alt so typing never sets them off.
#[derive(PartialEq, Eq, Debug)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

#[must_use]
pub fn shortcut(text: &str) -> Option<Keys> {
   let mut keys = Keys { key: String::new(), ctrl: false, shift: false, alt: false };
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_uppercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn path() {
      assert_eq!(first_path(42), "/channels/42/messages?after=0&limit=1");
   }

   #[test]
   fn picks_the_oldest() {
      assert_eq!(oldest(&[9, 3, 7]), Some(3));
      assert_eq!(oldest(&[]), None);
   }

   #[test]
   fn retry() {
      assert_eq!(retry_after_ms(r#"{"retry_after": 1.5}"#), 1500);
      assert_eq!(retry_after_ms("{}"), 1000);
      assert_eq!(retry_after_ms(r#"{"retry_after":999}"#), 60_000);
   }

   #[test]
   fn keys() {
      assert_eq!(shortcut("ctrl+home").map(|keys| keys.key), Some("HOME".to_owned()));
      assert_eq!(shortcut("home"), None);
      assert_eq!(shortcut(""), None);
   }
}
