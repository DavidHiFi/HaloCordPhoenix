//! Your saved ban reasons, with no Sunbird calls, so they test on the host.

/// One saved reason and how many seconds of their messages to delete with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
   pub text:           String,
   pub delete_seconds: u64,
}

/// The reasons Discord puts in its own ban box, for when none of yours fit.
pub const DEFAULT_REASONS: [&str; 3] = ["Inappropriate language", "Explicit content", "Spam account"];

/// The most message history a ban can delete, seven days in seconds.
pub const MAX_DELETE_SECONDS: u64 = 604_800;

/// The saved reasons from the setting: one per line as `reason | seconds`,
/// seconds blank or not a number meaning none. Blank lines are dropped.
#[must_use]
pub fn parse_reasons(text: &str) -> Vec<Reason> {
   let mut out = Vec::new();
   for line in text.lines() {
      let (reason, seconds) = match line.split_once('|') {
         Some((reason, seconds)) => (reason.trim(), seconds.trim()),
         None => (line.trim(), ""),
      };
      if reason.is_empty() {
         continue;
      }
      let delete_seconds = seconds.parse::<u64>().unwrap_or(0).min(MAX_DELETE_SECONDS);
      out.push(Reason {
         text: reason.to_owned(),
         delete_seconds,
      });
   }
   out
}

/// The ban request body for a reason and a delete window.
#[must_use]
pub fn ban_body(reason: &str, delete_seconds: u64) -> String {
   format!(
      "{{\"delete_message_seconds\":{},\"reason\":{}}}",
      delete_seconds.min(MAX_DELETE_SECONDS),
      json_string(reason)
   )
}

/// `text` as a quoted JSON string.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if ch.is_control() => {
            out.push_str(&format!("\\u{:04x}", u32::from(ch)));
         },
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// How a delete window reads in the confirm box.
#[must_use]
pub fn window_words(seconds: u64) -> String {
   match seconds {
      0 => "No messages are deleted".to_owned(),
      3600 => "Deletes their messages from the previous hour".to_owned(),
      21_600 => "Deletes their messages from the previous 6 hours".to_owned(),
      43_200 => "Deletes their messages from the previous 12 hours".to_owned(),
      86_400 => "Deletes their messages from the previous 24 hours".to_owned(),
      259_200 => "Deletes their messages from the previous 3 days".to_owned(),
      604_800 => "Deletes their messages from the previous 7 days".to_owned(),
      other => format!("Deletes their messages from the previous {other} seconds"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_saved_reasons() {
      let reasons = parse_reasons("Spam bots | 3600\nBe kind\n\n  Rude  | 86400 \nBad | nope\nHuge | 9999999");
      assert_eq!(
         reasons,
         vec![
            Reason { text: "Spam bots".into(), delete_seconds: 3600 },
            Reason { text: "Be kind".into(), delete_seconds: 0 },
            Reason { text: "Rude".into(), delete_seconds: 86_400 },
            Reason { text: "Bad".into(), delete_seconds: 0 },
            Reason { text: "Huge".into(), delete_seconds: MAX_DELETE_SECONDS },
         ]
      );
      assert_eq!(parse_reasons(""), Vec::<Reason>::new());
   }

   #[test]
   fn bodies_escape_reasons() {
      assert_eq!(
         ban_body("a \"quote\"", 3600),
         "{\"delete_message_seconds\":3600,\"reason\":\"a \\\"quote\\\"\"}"
      );
      assert_eq!(ban_body("plain", 0), "{\"delete_message_seconds\":0,\"reason\":\"plain\"}");
   }

   #[test]
   fn window_wording() {
      assert_eq!(window_words(0), "No messages are deleted");
      assert_eq!(window_words(3600), "Deletes their messages from the previous hour");
      assert_eq!(window_words(90), "Deletes their messages from the previous 90 seconds");
   }
}
