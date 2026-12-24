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

/// The full cover link for an album art file name, or empty when there is none.
#[must_use]
pub fn artwork_url(file: &str) -> String {
   if file.is_empty() {
      String::new()
   } else {
      format!("https://gensokyoradio.net/images/albums/500/{file}")
   }
}

/// Song start and end, given in unix seconds, as the activity's timestamps in milliseconds.
#[must_use]
pub const fn times_ms(start_s: u64, end_s: u64) -> (u64, u64) {
   (start_s.saturating_mul(1_000), end_s.saturating_mul(1_000))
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
   pub title:      String,
   pub artist:     String,
   pub artwork:    String,
   pub large_text: String,
   pub start_ms:   u64,
   pub end_ms:     u64,
}

/// The activity JSON the playing song shows as.
#[must_use]
pub fn activity(look: &Look) -> String {
   let mut out = "{\"type\":2".to_owned();
   for (key, value) in [("details", &look.title), ("state", &look.artist)] {
      if !value.trim().is_empty() {
         let _ = write!(out, ",\"{key}\":");
         json_string(value.trim(), &mut out);
      }
   }
   let assets: Vec<(&str, &String)> = [("large_image", &look.artwork), ("large_text", &look.large_text)]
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
      activity,
      artwork_url,
      poll_ms,
      times_ms,
   };

   #[test]
   fn poll_clamps() {
      assert_eq!(poll_ms(15.0, 15_000), 15_000);
      assert_eq!(poll_ms(1.0, 15_000), 5_000);
      assert_eq!(poll_ms(f64::NAN, 15_000), 15_000);
   }

   #[test]
   fn artwork_and_times() {
      assert_eq!(artwork_url(""), "");
      assert_eq!(artwork_url("a.jpg"), "https://gensokyoradio.net/images/albums/500/a.jpg");
      assert_eq!(times_ms(1_797_120_000, 1_797_120_240), (1_797_120_000_000, 1_797_120_240_000));
   }

   #[test]
   fn activity_shape() {
      let look = Look {
         title: "Song \"One\"".to_owned(),
         artist: "Band".to_owned(),
         artwork: "https://i.example/a.jpg".to_owned(),
         large_text: "Album".to_owned(),
         start_ms: 1_000,
         end_ms: 4_000,
      };
      let json = activity(&look);
      assert!(json.starts_with("{\"type\":2"), "{json}");
      assert!(json.contains("\"details\":\"Song \\\"One\\\"\""), "{json}");
      assert!(json.contains("\"timestamps\":{\"start\":1000,\"end\":4000}"), "{json}");
   }
}
