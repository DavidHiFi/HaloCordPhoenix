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

/// Stats.fm's placeholder cover, which shows nothing useful.
const PLACEHOLDER: &str = "2a96cbd8b46e442fc41c2b86b821562f";

/// The track's cover link, or empty when stats.fm only has the placeholder.
#[must_use]
pub fn artwork(url: &str) -> String {
   if url.contains(PLACEHOLDER) {
      String::new()
   } else {
      url.to_owned()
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

/// What the activity shows.
pub struct Look {
   pub listening: bool,
   pub title:     String,
   pub artist:    String,
   pub artwork:   String,
   pub large_text: String,
   pub buttons:   Vec<(String, String)>,
}

/// The activity JSON the stats.fm track shows as.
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
      poll_ms,
   };

   #[test]
   fn poll_clamps() {
      assert_eq!(poll_ms(16.0, 16_000), 16_000);
      assert_eq!(poll_ms(1.0, 16_000), 5_000);
      assert_eq!(poll_ms(f64::NAN, 16_000), 16_000);
   }

   #[test]
   fn placeholder_artwork_is_dropped() {
      assert_eq!(artwork("https://i.example/2a96cbd8b46e442fc41c2b86b821562f.jpg"), "");
      assert_eq!(artwork("https://i.example/cover.jpg"), "https://i.example/cover.jpg");
   }

   #[test]
   fn activity_shape() {
      let look = Look {
         listening: true,
         title: "Song \"One\"".to_owned(),
         artist: "Band".to_owned(),
         artwork: "https://i.example/a.jpg".to_owned(),
         large_text: "Album".to_owned(),
         buttons: vec![("View Song".to_owned(), "https://stats.fm/track/42".to_owned())],
      };
      let json = activity(&look);
      assert!(json.starts_with("{\"type\":2"), "{json}");
      assert!(json.contains("\"details\":\"Song \\\"One\\\"\""), "{json}");
      assert!(json.contains("\"large_text\":\"Album\""), "{json}");
   }
}
