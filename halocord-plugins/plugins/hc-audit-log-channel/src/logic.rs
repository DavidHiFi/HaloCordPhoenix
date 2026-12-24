//! Audit log entry words, with no Sunbird calls, so they test on the host.

/// What an audit log action type did, in plain words.
#[must_use]
pub const fn action_label(action_type: u64) -> &'static str {
   match action_type {
      1 => "Server settings changed",
      2 => "Channel created",
      3 => "Channel changed",
      4 => "Channel deleted",
      5 => "Member kicked",
      6 => "Members pruned",
      7 => "Member banned",
      8 => "Member unbanned",
      9 => "Member changed",
      10 => "Member roles changed",
      11 => "Member moved",
      12 => "Member disconnected",
      13 => "Bot added",
      14 => "Channel permission added",
      15 => "Channel permission changed",
      16 => "Channel permission removed",
      17 => "Message pinned",
      18 => "Message unpinned",
      20 => "AutoMod acted",
      21 => "AutoMod blocked a message",
      22 => "AutoMod flagged a message",
      _ => "Audit log entry",
   }
}

/// How many entries one fetch asks for, kept inside 10 to 100.
#[must_use]
pub fn page_size(requested: f64) -> u32 {
   if requested.is_finite() {
      ((requested) as i64).clamp(10, 100) as u32
   } else {
      50
   }
}

/// One entry as a line: what happened, who did it, who it was to, and why.
#[must_use]
pub fn entry_line(
   action_type: u64,
   actor: &str,
   target: Option<&str>,
   reason: &str,
   hide_names: bool,
) -> String {
   let who = if hide_names { "Someone" } else { actor };
   let mut line = format!("{} by {who}", action_label(action_type));
   if let Some(target) = target.filter(|target| !target.is_empty()) {
      line.push_str(&format!(": {}", if hide_names { "someone" } else { target }));
   }
   if !reason.is_empty() {
      line.push_str(&format!(" ({reason})"));
   }
   line
}

/// The text a page search matches against: the line plus the ids behind it.
#[must_use]
pub fn haystack(line: &str, actor_id: u64, target_id: u64) -> String {
   format!("{line} {actor_id} {target_id}").to_lowercase()
}

/// Whether an entry survives the page search box (blank matches everything).
#[must_use]
pub fn matches(haystack: &str, query: &str) -> bool {
   let query = query.trim().to_lowercase();
   query.is_empty() || haystack.contains(&query)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn labels() {
      assert_eq!(action_label(7), "Member banned");
      assert_eq!(action_label(999), "Audit log entry");
   }

   #[test]
   fn lines() {
      assert_eq!(
         entry_line(7, "ada#1", Some("bob#2"), "spam", false),
         "Member banned by ada#1: bob#2 (spam)"
      );
      assert_eq!(entry_line(2, "ada#1", None, "", false), "Channel created by ada#1");
      assert_eq!(entry_line(7, "ada#1", Some("bob#2"), "spam", true), "Member banned by Someone: someone (spam)");
   }

   #[test]
   fn search() {
      let hay = haystack("Member banned by ada", 5, 9);
      assert!(matches(&hay, "ADA"));
      assert!(matches(&hay, "9"));
      assert!(matches(&hay, ""));
      assert!(!matches(&hay, "carol"));
   }

   #[test]
   fn sizes_clamp() {
      assert_eq!(page_size(50.0), 50);
      assert_eq!(page_size(1.0), 10);
      assert_eq!(page_size(500.0), 100);
      assert_eq!(page_size(f64::NAN), 50);
   }
}
