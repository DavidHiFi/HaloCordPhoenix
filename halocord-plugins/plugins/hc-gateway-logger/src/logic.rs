//! One log line per gateway event.

/// Longest event text written to the log; the rest is counted, not written.
pub const MOST: usize = 4000;

/// Events that carry session details: only their name and size go to the log.
const PRIVATE: [&str; 4] = ["READY", "READY_SUPPLEMENTAL", "SESSIONS_REPLACE", "AUTH_SESSION_CHANGE"];

/// The log line for event `name` whose data reads `text`.
#[must_use]
pub fn line(name: &str, text: &str) -> String {
   if PRIVATE.contains(&name) {
      return format!("{name} ({} bytes, not shown)", text.len());
   }
   if text.len() <= MOST {
      return format!("{name} {text}");
   }
   let mut cut = MOST;
   while !text.is_char_boundary(cut) {
      cut -= 1;
   }
   format!("{name} {}... ({} more bytes)", &text[..cut], text.len() - cut)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn writes_small_events_whole() {
      assert_eq!(line("TYPING_START", "{\"a\":1}"), "TYPING_START {\"a\":1}");
   }

   #[test]
   fn hides_session_events() {
      assert_eq!(line("READY", "{\"session_id\":\"x\"}"), "READY (18 bytes, not shown)");
   }

   #[test]
   fn cuts_long_events_on_a_character() {
      let text = "é".repeat(MOST);
      let out = line("X", &text);
      assert!(out.ends_with(&format!("... ({} more bytes)", text.len() - MOST)));
      assert!(out.len() < MOST + 40);
   }
}
