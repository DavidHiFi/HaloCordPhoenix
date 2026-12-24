use std::fmt::Write as _;

/// Seconds between polls, clamped to a sane range, or the fallback when unusable.
#[must_use]
pub fn poll_ms(seconds: f64, fallback_ms: u32) -> u32 {
   if seconds.is_finite() {
      let ms = seconds.clamp(5.0, 60.0) * 1000.0;
      ms as u32
   } else {
      fallback_ms
   }
}

/// The server address with no trailing slash, or None when empty.
#[must_use]
pub fn base_url(server: &str) -> Option<String> {
   let server = server.trim().trim_end_matches('/');
   if server.is_empty() {
      None
   } else if server.contains("://") {
      Some(server.to_owned())
   } else {
      Some(format!("https://{server}"))
   }
}

/// A session counts as playing while it is unfinished and was updated within the last 30 seconds.
#[must_use]
pub const fn active(updated_ms: u64, finished: bool, now_ms: u64) -> bool {
   !finished && updated_ms > 0 && now_ms.saturating_sub(updated_ms) <= 30_000
}

/// The second line: the series and author, or just the author, or a plain fallback.
#[must_use]
pub fn state_text(series: &str, author: &str) -> String {
   match (series.trim(), author.trim()) {
      ("", "") => "AudioBook".to_owned(),
      (s, "") => s.to_owned(),
      ("", a) => a.to_owned(),
      (s, a) => format!("{s} \u{2022} {a}"),
   }
}

fn json_string(value: &str, out: &mut String) {
   out.push('"');
   for ch in value.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if c.is_control() => {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
         },
         c => out.push(c),
      }
   }
   out.push('"');
}

/// The login request body with the username and password as JSON strings.
#[must_use]
pub fn login_body(username: &str, password: &str) -> String {
   let mut out = "{\"username\":".to_owned();
   json_string(username, &mut out);
   out.push_str(",\"password\":");
   json_string(password, &mut out);
   out.push('}');
   out
}

/// The cover link for a library item. The server gives out covers without a sign-in, so the link
/// never carries the session token: everyone who sees the activity can read the link.
#[must_use]
pub fn cover_url(base: &str, item_id: &str) -> String {
   if item_id.is_empty() {
      String::new()
   } else {
      format!("{base}/api/items/{item_id}/cover")
   }
}

/// Start and end timestamps from where you are in the book, in milliseconds.
#[must_use]
pub fn times(current_s: f64, duration_s: f64, now_ms: u64) -> (u64, u64) {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped by max(0) and finite check")]
   let current_ms = if current_s.is_finite() { (current_s.max(0.0) * 1000.0) as u64 } else { 0 };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped by max(0) and finite check")]
   let duration_ms = if duration_s.is_finite() { (duration_s.max(0.0) * 1000.0) as u64 } else { 0 };
   if duration_ms == 0 {
      return (0, 0);
   }
   let start = now_ms.saturating_sub(current_ms);
   let end = if duration_ms >= current_ms {
      now_ms.saturating_add(duration_ms - current_ms)
   } else {
      now_ms
   };
   (start, end)
}

/// What the activity shows.
pub struct Look {
   pub title:    String,
   pub state:    String,
   pub artwork:  String,
   pub start_ms: u64,
   pub end_ms:   u64,
}

/// The activity JSON the book shows as.
#[must_use]
pub fn activity(look: &Look) -> String {
   let mut out = "{\"type\":2".to_owned();
   for (key, value) in [("details", &look.title), ("state", &look.state)] {
      if !value.trim().is_empty() {
         let _ = write!(out, ",\"{key}\":");
         json_string(value.trim(), &mut out);
      }
   }
   if !look.artwork.trim().is_empty() {
      out.push_str(",\"assets\":{\"large_image\":");
      json_string(look.artwork.trim(), &mut out);
      out.push('}');
   }
   if look.end_ms > look.start_ms && look.start_ms > 0 {
      let _ = write!(out, ",\"timestamps\":{{\"start\":{},\"end\":{}}}", look.start_ms, look.end_ms);
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::{
      Look,
      active,
      activity,
      base_url,
      cover_url,
      login_body,
      poll_ms,
      state_text,
      times,
   };

   #[test]
   fn poll_clamps() {
      assert_eq!(poll_ms(10.0, 10_000), 10_000);
      assert_eq!(poll_ms(1.0, 10_000), 5_000);
      assert_eq!(poll_ms(f64::NAN, 10_000), 10_000);
   }

   #[test]
   fn bases_and_active_window() {
      assert_eq!(base_url(""), None);
      assert_eq!(base_url("  "), None);
      assert_eq!(base_url("example.com/"), Some("https://example.com".to_owned()));
      assert_eq!(base_url("http://localhost:3333/"), Some("http://localhost:3333".to_owned()));
      assert!(active(1_000, false, 31_000));
      assert!(!active(1_000, false, 31_001));
      assert!(!active(1_000, true, 1_500));
      assert!(!active(0, false, 1_500));
   }

   #[test]
   fn words_and_links() {
      assert_eq!(state_text("Mistborn", "Sanderson"), "Mistborn \u{2022} Sanderson");
      assert_eq!(state_text("", "Sanderson"), "Sanderson");
      assert_eq!(state_text("", ""), "AudioBook");
      assert_eq!(login_body("a\"b", "p\\x"), "{\"username\":\"a\\\"b\",\"password\":\"p\\\\x\"}");
      assert_eq!(cover_url("https://h", "item1"), "https://h/api/items/item1/cover");
      assert_eq!(cover_url("https://h", ""), "");
      assert_eq!(times(60.0, 600.0, 1_000_000), (940_000, 1_540_000));
      assert_eq!(times(60.0, 0.0, 1_000_000), (0, 0));
   }

   #[test]
   fn activity_shape() {
      let look = Look {
         title: "Book \"One\"".to_owned(),
         state: "Author".to_owned(),
         artwork: "https://h/cover".to_owned(),
         start_ms: 1_000,
         end_ms: 4_000,
      };
      let json = activity(&look);
      assert!(json.starts_with("{\"type\":2"), "{json}");
      assert!(json.contains("\"details\":\"Book \\\"One\\\"\""), "{json}");
      assert!(json.contains("\"timestamps\":{\"start\":1000,\"end\":4000}"), "{json}");
   }
}
