//! Pure helpers for Sent From My Uname, kept apart so they can be tested without the host.

/// The ids in a comma separated list, ignoring blanks and anything that is not a number.
pub fn listed(text: &str) -> Vec<u64> {
   text.split(',').filter_map(|entry| entry.trim().parse().ok()).collect()
}

/// What to do with a message the user sends.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
   /// Leave it as it is.
   Keep,
   /// Send this text in its place.
   Replace(String),
}

/// What happens to `text` sent in `channel`, with `allowed` channels (empty for all), the
/// `escape` word that skips the signature, and the `signature` itself.
pub fn sign(
   text: &str,
   channel: Option<u64>,
   allowed: &[u64],
   escape: &str,
   signature: &str,
) -> Plan {
   let escape = escape.trim();
   if !escape.is_empty()
      && let Some(rest) = text.strip_prefix(escape).and_then(|rest| rest.strip_prefix(' '))
   {
      return Plan::Replace(rest.to_owned());
   }
   if !allowed.is_empty() && !channel.is_some_and(|channel| allowed.contains(&channel)) {
      return Plan::Keep;
   }
   if text.trim().is_empty() || signature.trim().is_empty() {
      return Plan::Keep;
   }
   Plan::Replace(format!("{text}\n\nSent from my {}", signature.trim()))
}

/// The automatic signature, like `Sunbird 1.2.0 on Windows`.
pub fn automatic(platform: &str, version: Option<&str>) -> String {
   match version.map(str::trim).filter(|version| !version.is_empty()) {
      Some(version) => format!("HaloCord {version} on {platform}"),
      None => format!("HaloCord on {platform}"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_channel_lists() {
      assert_eq!(listed(" 111, 222 ,,x"), vec![111, 222]);
      assert!(listed("").is_empty());
   }

   #[test]
   fn signs_messages() {
      let plan = sign("hi", Some(1), &[], "nouname", "HaloCord on Windows");
      assert_eq!(plan, Plan::Replace("hi\n\nSent from my HaloCord on Windows".to_owned()));
   }

   #[test]
   fn escape_word_skips_and_is_removed() {
      let plan = sign("nouname hi", Some(1), &[], "nouname", "x");
      assert_eq!(plan, Plan::Replace("hi".to_owned()));
      let plain = Plan::Replace("nounamehi\n\nSent from my x".to_owned());
      assert_eq!(sign("nounamehi", Some(1), &[], "", "x"), plain);
   }

   #[test]
   fn only_listed_channels_when_set() {
      assert_eq!(sign("hi", Some(3), &[1, 2], "", "x"), Plan::Keep);
      assert_eq!(sign("hi", None, &[1], "", "x"), Plan::Keep);
      assert!(matches!(sign("hi", Some(2), &[1, 2], "", "x"), Plan::Replace(_)));
   }

   #[test]
   fn builds_the_automatic_signature() {
      assert_eq!(automatic("Windows", Some("1.2.0")), "HaloCord 1.2.0 on Windows");
      assert_eq!(automatic("Linux", None), "HaloCord on Linux");
   }
}
