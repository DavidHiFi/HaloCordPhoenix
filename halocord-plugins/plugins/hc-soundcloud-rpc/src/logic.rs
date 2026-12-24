use std::fmt::Write as _;

/// Seconds between polls, clamped to the original slider's range.
#[must_use]
pub fn poll_ms(seconds: f64) -> u32 {
   if seconds.is_finite() {
      let ms = seconds.clamp(5.0, 60.0) * 1000.0;
      ms as u32
   } else {
      10_000
   }
}

/// A track still counts as playing for a minute after it should have ended,
/// for pauses.
#[must_use]
pub fn still_playing(played_ms: u64, duration_ms: u64, now_ms: u64) -> bool {
   now_ms <= played_ms.saturating_add(duration_ms).saturating_add(60_000)
}

/// Big artwork instead of the small thumbnail SoundCloud hands out.
#[must_use]
pub fn artwork(url: &str) -> String {
   url.replace("-large", "-t500x500")
}

/// Unix time in milliseconds for an ISO-8601 UTC stamp like
/// `2026-12-13T04:05:06Z`. None for anything else.
#[must_use]
pub fn epoch_ms(stamp: &str) -> Option<u64> {
   let bytes = stamp.as_bytes();
   if bytes.len() < 19 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || bytes.get(10) != Some(&b'T') {
      return None;
   }
   let num = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
   let (year, month, day, hour, minute, second) = (
      num(0..4)?,
      num(5..7)?,
      num(8..10)?,
      num(11..13)?,
      num(14..16)?,
      num(17..19)?,
   );
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   // Days-from-civil (Howard Hinnant's algorithm), then the time of day.
   let y = if month <= 2 { year - 1 } else { year };
   let era = if y >= 0 { y } else { y - 399 } / 400;
   let yoe = y - era * 400;
   let mp = (month + 9) % 12;
   let doy = (153 * mp + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + doe - 719_468;
   let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
   u64::try_from(secs).ok().map(|secs| secs.saturating_mul(1_000))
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

/// What the activity shows.
pub struct Look {
   pub listening: bool,
   pub title:     String,
   pub artist:    String,
   pub artwork:   String,
   pub small:     String,
   pub start_ms:  u64,
   pub end_ms:    u64,
   pub buttons:   Vec<(String, String)>,
}

/// The activity JSON SoundCloud shows as.
#[must_use]
pub fn activity(look: &Look) -> String {
   let kind = if look.listening { 2 } else { 0 };
   let mut out = format!("{{\"type\":{kind}");
   for (key, value) in [("details", &look.title), ("state", &look.artist)] {
      if !value.trim().is_empty() {
         let _ = write!(out, ",\"{key}\":");
         json_string(value.trim(), &mut out);
      }
   }
   let assets: Vec<(&str, &String)> = [("large_image", &look.artwork), ("small_image", &look.small)]
      .into_iter()
      .filter(|(_, value)| !value.trim().is_empty())
      .collect();
   if !assets.is_empty() {
      out.push_str(",\"assets\":{");
      for (index, (key, value)) in assets.into_iter().enumerate() {
         if index > 0 {
            out.push(',');
         }
         let _ = write!(out, "\"{key}\":");
         json_string(value.trim(), &mut out);
      }
      out.push('}');
   }
   if look.end_ms > look.start_ms {
      let _ = write!(out, ",\"timestamps\":{{\"start\":{},\"end\":{}}}", look.start_ms, look.end_ms);
   }
   let buttons: Vec<&(String, String)> = look.buttons.iter().filter(|(label, url)| !label.trim().is_empty() && url.starts_with("https://")).take(2).collect();
   if !buttons.is_empty() {
      out.push_str(",\"buttons\":[");
      for (index, (label, url)) in buttons.into_iter().enumerate() {
         if index > 0 {
            out.push(',');
         }
         out.push_str("{\"label\":");
         json_string(label.trim(), &mut out);
         out.push_str(",\"url\":");
         json_string(url.trim(), &mut out);
         out.push('}');
      }
      out.push(']');
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::{
      Look,
      activity,
      artwork,
      epoch_ms,
      poll_ms,
      still_playing,
   };

   #[test]
   fn poll_clamps() {
      assert_eq!(poll_ms(10.0), 10_000);
      assert_eq!(poll_ms(1.0), 5_000);
      assert_eq!(poll_ms(f64::NAN), 10_000);
   }

   #[test]
   fn grace_window() {
      assert!(still_playing(1_000, 10_000, 11_000));
      assert!(still_playing(1_000, 10_000, 70_000));
      assert!(!still_playing(1_000, 10_000, 71_001));
   }

   #[test]
   fn artwork_upgrades() {
      assert_eq!(artwork("https://i1.sndcdn.com/abc-large.jpg"), "https://i1.sndcdn.com/abc-t500x500.jpg");
   }

   #[test]
   fn epochs_parse() {
      assert_eq!(epoch_ms("1970-01-01T00:00:00Z"), Some(0));
      assert_eq!(epoch_ms("1970-01-02T00:00:00Z"), Some(86_400_000));
      assert_eq!(epoch_ms("2026-12-13T00:00:00Z"), Some(1_797_120_000_000));
      assert_eq!(epoch_ms("nonsense"), None);
      assert_eq!(epoch_ms("2026-13-01T00:00:00Z"), None);
   }

   #[test]
   fn activity_shape() {
      let look = Look {
         listening: true,
         title: "Song \"One\"".to_owned(),
         artist: "Band".to_owned(),
         artwork: "https://i.example/a.jpg".to_owned(),
         small: String::new(),
         start_ms: 1_000,
         end_ms: 4_000,
         buttons: vec![("Listen".to_owned(), "https://soundcloud.com/x".to_owned())],
      };
      let json = activity(&look);
      assert!(json.starts_with("{\"type\":2"), "{json}");
      assert!(json.contains("\"details\":\"Song \\\"One\\\"\""), "{json}");
      assert!(json.contains("\"timestamps\":{\"start\":1000,\"end\":4000}"), "{json}");
   }
}
