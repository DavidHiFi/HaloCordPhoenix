//! Reads and rewrites the `d` of a voice state frame (opcode 4), kept free of
//! the SDK so it tests on the host. The web original forced `self_video` off in
//! Discord's voice identify; Phoenix sends the same fact as opcode 4 on join.

fn skip_space(text: &str, mut at: usize) -> usize {
   while text[at..].starts_with([' ', '\t', '\n', '\r']) {
      at += 1;
   }
   at
}

/// Where `key`'s value starts in `d`, or none when the key is absent.
fn value_at(d: &str, key: &str) -> Option<usize> {
   let quoted = format!("\"{key}\"");
   let found = d.find(&quoted)?;
   let colon = skip_space(d, found + quoted.len());
   d[colon..].starts_with(':').then(|| skip_space(d, colon + 1))
}

/// The channel a voice frame joins: `Some(Some(id))` when it names one,
/// `Some(None)` when it leaves (`null`), and none when the frame has no
/// `channel_id` at all.
#[must_use]
pub fn channel_of(d: &str) -> Option<Option<String>> {
   let value = value_at(d, "channel_id")?;
   let rest = &d[value..];
   if rest.starts_with("null") {
      return Some(None);
   }
   let open = rest.find('"')?;
   let close = value + open + 1 + rest[open + 1..].find('"')?;
   Some(Some(d[value + open + 1..close].to_owned()))
}

/// Whether the frame joins or moves to a channel other than `last`, which is
/// the moment the web original forced the camera off.
#[must_use]
pub fn joining(last: Option<&str>, d: &str) -> bool {
   matches!(channel_of(d), Some(Some(channel)) if last != Some(channel.as_str()))
}

/// `d` with `self_video` forced to false, or none when it was not true.
#[must_use]
pub fn camera_off(d: &str) -> Option<String> {
   let value = value_at(d, "self_video")?;
   let rest = &d[value..];
   rest.starts_with("true").then(|| format!("{}false{}", &d[..value], &rest[4..]))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_channels() {
      assert_eq!(channel_of(r#"{"channel_id":"111","self_video":true}"#), Some(Some("111".to_owned())));
      assert_eq!(channel_of(r#"{"channel_id":null}"#), Some(None));
      assert_eq!(channel_of(r#"{"self_video":true}"#), None);
      assert_eq!(channel_of(r#"{ "channel_id" : "9" }"#), Some(Some("9".to_owned())));
   }

   #[test]
   fn joining_only_on_a_new_channel() {
      let join = r#"{"channel_id":"111","self_video":true}"#;
      assert!(joining(None, join));
      assert!(!joining(Some("111"), join));
      assert!(joining(Some("222"), join));
      assert!(!joining(Some("111"), r#"{"channel_id":null}"#));
   }

   #[test]
   fn forces_camera_off() {
      assert_eq!(
         camera_off(r#"{"channel_id":"111","self_video":true,"self_mute":false}"#).as_deref(),
         Some(r#"{"channel_id":"111","self_video":false,"self_mute":false}"#)
      );
      assert_eq!(camera_off(r#"{"self_video":false}"#), None);
      assert_eq!(camera_off(r#"{"self_mute":true}"#), None);
   }
}
