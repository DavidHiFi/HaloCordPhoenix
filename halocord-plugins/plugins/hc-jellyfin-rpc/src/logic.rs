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

/// Jellyfin ticks (100 nanoseconds each) as milliseconds.
#[must_use]
pub const fn ticks_ms(ticks: u64) -> u64 {
   ticks / 10_000
}

/// `S01E02` style episode text, or empty when neither number is known.
#[must_use]
pub fn episode_text(season: Option<u64>, episode: Option<u64>) -> String {
   match (season, episode) {
      (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
      (Some(s), None) => format!("S{s:02}"),
      (None, Some(e)) => format!("E{e:02}"),
      (None, None) => String::new(),
   }
}

/// The cover link for an item. Episodes use the series cover when asked.
/// Jellyfin gives out covers without a sign-in, so the link never carries the API key: everyone who
/// sees the activity can read the link.
#[must_use]
pub fn cover_url(base: &str, item_id: &str, series_id: &str, is_episode: bool, series_cover: bool, has_primary: bool) -> String {
   if !has_primary || item_id.is_empty() {
      return String::new();
   }
   let id = if is_episode && series_cover && !series_id.is_empty() { series_id } else { item_id };
   format!("{base}/Items/{id}/Images/Primary")
}

/// Start and end timestamps from your place in the item, in milliseconds.
#[must_use]
pub const fn times(position_ms: u64, duration_ms: u64, now_ms: u64) -> (u64, u64) {
   if duration_ms == 0 {
      return (0, 0);
   }
   let start = now_ms.saturating_sub(position_ms);
   let end = if duration_ms >= position_ms {
      now_ms.saturating_add(duration_ms - position_ms)
   } else {
      now_ms
   };
   (start, end)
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

/// What the activity shows. `kind` is Discord's: 2 listening, 3 watching.
pub struct Look {
   pub kind:       u8,
   pub title:      String,
   pub state:      String,
   pub artwork:    String,
   pub large_text: String,
   pub start_ms:   u64,
   pub end_ms:     u64,
}

/// The activity JSON the playing item shows as.
#[must_use]
pub fn activity(look: &Look) -> String {
   let mut out = format!("{{\"type\":{}", look.kind);
   for (key, value) in [("details", &look.title), ("state", &look.state)] {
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
      base_url,
      cover_url,
      episode_text,
      poll_ms,
      ticks_ms,
      times,
   };

   #[test]
   fn poll_clamps() {
      assert_eq!(poll_ms(10.0, 10_000), 10_000);
      assert_eq!(poll_ms(1.0, 10_000), 5_000);
      assert_eq!(poll_ms(f64::NAN, 10_000), 10_000);
   }

   #[test]
   fn ticks_episodes_and_covers() {
      assert_eq!(ticks_ms(10_000_000), 1_000);
      assert_eq!(episode_text(Some(1), Some(2)), "S01E02");
      assert_eq!(episode_text(Some(12), None), "S12");
      assert_eq!(episode_text(None, Some(3)), "E03");
      assert_eq!(episode_text(None, None), "");
      assert_eq!(
         cover_url("https://h", "ep1", "ser1", true, true, true),
         "https://h/Items/ser1/Images/Primary"
      );
      assert_eq!(
         cover_url("https://h", "ep1", "ser1", true, false, true),
         "https://h/Items/ep1/Images/Primary"
      );
      assert_eq!(cover_url("https://h", "ep1", "ser1", true, true, false), "");
      assert_eq!(base_url("jelly.example.com/"), Some("https://jelly.example.com".to_owned()));
      assert_eq!(times(60_000, 600_000, 1_000_000), (940_000, 1_540_000));
      assert_eq!(times(60_000, 0, 1_000_000), (0, 0));
   }

   #[test]
   fn activity_shape() {
      let look = Look {
         kind: 3,
         title: "Film \"One\"".to_owned(),
         state: "(2024)".to_owned(),
         artwork: "https://h/cover".to_owned(),
         large_text: String::new(),
         start_ms: 1_000,
         end_ms: 4_000,
      };
      let json = activity(&look);
      assert!(json.starts_with("{\"type\":3"), "{json}");
      assert!(json.contains("\"details\":\"Film \\\"One\\\"\""), "{json}");
      assert!(json.contains("\"timestamps\":{\"start\":1000,\"end\":4000}"), "{json}");
   }
}
