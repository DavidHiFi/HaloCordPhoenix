//! Last.fm's now playing as a Discord activity: the API address, templates and the activity.

use std::fmt::Write as _;

/// Last.fm's grey star, shown when a track has no cover; it is better left out.
const PLACEHOLDER: &str = "2a96cbd8b46e442fc41c2b86b821562f";
pub const LOGO: &str = "https://www.last.fm/static/images/lastfm_avatar_twitter.52a5d69a85ac.png";

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Track {
   pub name:   String,
   pub artist: String,
   pub album:  String,
   pub url:    String,
   pub image:  Option<String>,
}

impl Track {
   #[must_use]
   pub fn key(&self) -> String {
      format!("{}\u{1}{}", self.artist, self.name)
   }
}

#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         out.push(char::from(byte));
      } else {
         let _ = write!(out, "%{byte:02X}");
      }
   }
   out
}

#[must_use]
pub fn recent_url(user: &str, key: &str) -> String {
   format!(
      "https://ws.audioscrobbler.com/2.0/?method=user.getrecenttracks&user={}&api_key={}&format=json&limit=1",
      encode(user.trim()),
      encode(key.trim())
   )
}

#[must_use]
pub fn profile_url(user: &str) -> String {
   format!("https://www.last.fm/user/{}", encode(user.trim()))
}

/// A cover link worth showing: a web address that is not Last.fm's empty star.
#[must_use]
pub fn usable_image(url: &str) -> Option<String> {
   let url = url.trim();
   (url.starts_with("https://") && !url.contains(PLACEHOLDER)).then(|| url.to_owned())
}

/// A Last.fm API key is 32 hex characters.
#[must_use]
pub fn looks_like_key(key: &str) -> bool {
   let key = key.trim();
   key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `{track}`, `{artist}` and `{album}` filled in.
#[must_use]
pub fn fill(template: &str, track: &Track) -> String {
   template.replace("{track}", &track.name).replace("{artist}", &track.artist).replace("{album}", &track.album).trim().to_owned()
}

/// Discord wants 2 to 128 characters in an activity's text lines.
#[must_use]
pub fn clip(text: &str) -> Option<String> {
   clip_to(text, 128)
}

#[must_use]
pub fn clip_to(text: &str, most: usize) -> Option<String> {
   let text = text.trim();
   let count = text.chars().count();
   if count == 0 {
      None
   } else if count == 1 {
      Some(format!("{text} "))
   } else if count <= most {
      Some(text.to_owned())
   } else {
      Some(format!("{}...", text.chars().take(most.saturating_sub(3)).collect::<String>()))
   }
}

fn json_string(text: &str, out: &mut String) {
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", letter as u32);
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Look {
   /// 2 listening, 0 playing.
   pub kind:       u8,
   pub details:    Option<String>,
   pub state:      Option<String>,
   pub large:      Option<String>,
   pub large_text: Option<String>,
   pub small:      Option<String>,
   pub small_text: Option<String>,
   pub start:      Option<u64>,
   /// At most two, each a label of up to 32 characters and a web address.
   pub buttons:    Vec<(String, String)>,
   pub display:    u8,
}

fn field(out: &mut String, key: &str, value: Option<&String>, first: &mut bool) {
   if let Some(value) = value {
      if !*first {
         out.push(',');
      }
      *first = false;
      let _ = write!(out, "\"{key}\":");
      json_string(value, out);
   }
}

/// The RPC `SET_ACTIVITY` object.
#[must_use]
pub fn activity(look: &Look) -> String {
   let mut out = format!("{{\"type\":{},\"status_display_type\":{}", look.kind, look.display.min(2));
   for (key, value) in [("details", &look.details), ("state", &look.state)] {
      if let Some(value) = value {
         let _ = write!(out, ",\"{key}\":");
         json_string(value, &mut out);
      }
   }
   let assets = [("large_image", &look.large), ("large_text", &look.large_text), ("small_image", &look.small), ("small_text", &look.small_text)];
   if assets.iter().any(|(_, value)| value.is_some()) {
      out.push_str(",\"assets\":{");
      let mut first = true;
      for (key, value) in assets {
         field(&mut out, key, value.as_ref(), &mut first);
      }
      out.push('}');
   }
   if let Some(start) = look.start {
      let _ = write!(out, ",\"timestamps\":{{\"start\":{start}}}");
   }
   let buttons: Vec<&(String, String)> = look.buttons.iter().filter(|(label, url)| !label.trim().is_empty() && url.starts_with("https://")).take(2).collect();
   if !buttons.is_empty() {
      out.push_str(",\"buttons\":[");
      for (index, (label, url)) in buttons.into_iter().enumerate() {
         if index > 0 {
            out.push(',');
         }
         out.push_str("{\"label\":");
         json_string(&clip_to(label, 32).unwrap_or_default(), &mut out);
         out.push_str(",\"url\":");
         json_string(url, &mut out);
         out.push('}');
      }
      out.push(']');
   }
   out.push('}');
   out
}

/// Seconds between checks, kept between 5 and 600; Last.fm asks for no more than a few calls a second.
#[must_use]
pub fn poll_ms(seconds: f64) -> u32 {
   if !seconds.is_finite() {
      return 15_000;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let ms = (seconds.clamp(5.0, 600.0) * 1000.0) as u32;
   ms
}

#[cfg(test)]
mod tests {
   use super::*;

   fn track() -> Track {
      Track {
         name:   "Song".to_owned(),
         artist: "Band".to_owned(),
         album:  "Record".to_owned(),
         url:    "https://www.last.fm/music/Band/_/Song".to_owned(),
         image:  None,
      }
   }

   #[test]
   fn addresses() {
      assert_eq!(
         recent_url(" me you ", "abc"),
         "https://ws.audioscrobbler.com/2.0/?method=user.getrecenttracks&user=me%20you&api_key=abc&format=json&limit=1"
      );
      assert_eq!(profile_url("a/b"), "https://www.last.fm/user/a%2Fb");
      assert_eq!(usable_image("https://lastfm.freetls.fastly.net/i/u/300x300/2a96cbd8b46e442fc41c2b86b821562f.png"), None);
      assert_eq!(usable_image("https://x/a.png"), Some("https://x/a.png".to_owned()));
      assert_eq!(usable_image(""), None);
      assert!(looks_like_key("0123456789abcdef0123456789ABCDEF"));
      assert!(!looks_like_key("short"));
   }

   #[test]
   fn templates() {
      assert_eq!(fill("{track} - {artist} ({album})", &track()), "Song - Band (Record)");
      assert_eq!(clip_to("abcdefghij", 6), Some("abc...".to_owned()));
      assert_eq!(clip(" "), None);
   }

   #[test]
   fn activities() {
      let look = Look {
         kind:       2,
         details:    Some("Song".to_owned()),
         state:      Some("by Band".to_owned()),
         large:      None,
         large_text: Some("Record".to_owned()),
         small:      Some(LOGO.to_owned()),
         small_text: Some("Last.fm".to_owned()),
         start:      Some(5),
         buttons:    vec![
            ("Open on Last.fm".to_owned(), "https://www.last.fm/x".to_owned()),
            ("bad".to_owned(), "javascript:1".to_owned()),
            ("Profile".to_owned(), "https://www.last.fm/user/me".to_owned()),
         ],
         display:    1,
      };
      let json = activity(&look);
      assert!(json.starts_with(r#"{"type":2,"status_display_type":1,"details":"Song","state":"by Band","assets":{"large_text":"Record","small_image":"https://"#));
      assert!(json.ends_with(
         r#""timestamps":{"start":5},"buttons":[{"label":"Open on Last.fm","url":"https://www.last.fm/x"},{"label":"Profile","url":"https://www.last.fm/user/me"}]}"#
      ));
      assert_eq!(activity(&Look::default()), r#"{"type":0,"status_display_type":0}"#);
      assert_eq!(poll_ms(1.0), 5000);
   }
}
