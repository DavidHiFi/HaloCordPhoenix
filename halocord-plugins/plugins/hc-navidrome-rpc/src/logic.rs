//! Navidrome's now playing as a Discord activity: Subsonic sign-in, templates and the activity.

use std::fmt::Write as _;

/// The Subsonic API version this speaks; Navidrome takes any recent one.
pub const API_VERSION: &str = "1.16.1";
pub const CLIENT: &str = "HaloCord";

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Track {
   pub id:           String,
   pub title:        String,
   pub artists:      Vec<String>,
   pub album:        String,
   pub album_artist: String,
   /// Seconds.
   pub duration:     u64,
   pub minutes_ago:  u64,
}

impl Track {
   #[must_use]
   pub fn artist(&self) -> &str {
      self.artists.first().map_or(self.album_artist.as_str(), String::as_str)
   }
}

/// `%TRACK%`, `%ARTIST%`, `%ARTISTS%` and `%ALBUM%` filled in from `track`.
#[must_use]
pub fn fill(template: &str, track: &Track) -> String {
   template
      .replace("%TRACK%", &track.title)
      .replace("%ARTISTS%", &track.artists.join(", "))
      .replace("%ARTIST%", track.artist())
      .replace("%ALBUM%", &track.album)
      .trim()
      .to_owned()
}

/// Discord wants 2 to 128 characters in an activity's text lines.
#[must_use]
pub fn clip(text: &str) -> Option<String> {
   let text = text.trim();
   match text.chars().count() {
      0 => None,
      1 => Some(format!("{text} ")),
      2..=128 => Some(text.to_owned()),
      _ => Some(format!("{}...", text.chars().take(125).collect::<String>())),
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

/// MD5, which Subsonic's token sign-in needs. Not used for anything secret beyond that.
#[must_use]
pub fn md5_hex(input: &[u8]) -> String {
   const SHIFTS: [u32; 64] = [
      7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4,
      11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
   ];
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "MD5's constants are the low 32 bits")]
   let table: Vec<u32> = (0..64).map(|index: i32| (f64::from(index + 1).sin().abs() * 4_294_967_296.0) as u32).collect();
   let mut message = input.to_vec();
   let bits = (input.len() as u64).wrapping_mul(8);
   message.push(0x80);
   while message.len() % 64 != 56 {
      message.push(0);
   }
   message.extend_from_slice(&bits.to_le_bytes());
   let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
   for block in message.as_chunks::<64>().0 {
      let words: Vec<u32> = block.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
      let [mut a, mut b, mut c, mut d] = state;
      for round in 0..64 {
         let (mixed, index) = match round / 16 {
            0 => ((b & c) | (!b & d), round),
            1 => ((d & b) | (!d & c), (5 * round + 1) % 16),
            2 => (b ^ c ^ d, (3 * round + 5) % 16),
            _ => (c ^ (b | !d), (7 * round) % 16),
         };
         let next = d;
         d = c;
         c = b;
         b = b.wrapping_add(a.wrapping_add(mixed).wrapping_add(table[round]).wrapping_add(words[index]).rotate_left(SHIFTS[round]));
         a = next;
      }
      state = [state[0].wrapping_add(a), state[1].wrapping_add(b), state[2].wrapping_add(c), state[3].wrapping_add(d)];
   }
   let mut out = String::with_capacity(32);
   for word in state {
      for byte in word.to_le_bytes() {
         let _ = write!(out, "{byte:02x}");
      }
   }
   out
}

/// The server's address without a trailing slash, or None when it is not a web address.
#[must_use]
pub fn server(text: &str) -> Option<String> {
   let text = text.trim().trim_end_matches('/');
   let lower = text.to_ascii_lowercase();
   let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
   (!rest.is_empty() && !rest.contains(char::is_whitespace)).then(|| text.to_owned())
}

/// A Subsonic call with token sign-in, so the password itself never leaves the machine.
#[must_use]
pub fn api_url(server: &str, method: &str, user: &str, password: &str, salt: &str) -> String {
   let token = md5_hex(format!("{password}{salt}").as_bytes());
   format!(
      "{server}/rest/{method}?u={}&t={token}&s={}&v={API_VERSION}&c={CLIENT}&f=json",
      encode(user),
      encode(salt)
   )
}

/// A failed call's error without what follows `?` in its address: that part holds the sign-in token.
#[must_use]
pub fn without_address(error: &str, url: &str) -> String {
   let query = url.find('?').map_or("", |at| &url[at..]);
   if query.is_empty() { error.to_owned() } else { error.replace(query, "") }
}

/// A fresh salt for each call, from the clock and a counter.
#[must_use]
pub fn salt(now: u64, count: u64) -> String {
   md5_hex(format!("{now}:{count}").as_bytes())[..12].to_owned()
}

/// Apple's free, keyless search for an album's cover.
#[must_use]
pub fn artwork_search(artist: &str, album: &str) -> String {
   format!("https://itunes.apple.com/search?media=music&entity=album&limit=1&term={}", encode(&format!("{artist} {album}")))
}

/// Apple's cover links name their size; ask for a sharp 512 pixel one.
#[must_use]
pub fn bigger_artwork(url: &str) -> String {
   url.rfind("100x100").map_or_else(|| url.to_owned(), |at| format!("{}512x512{}", &url[..at], &url[at + 7..]))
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

/// What the activity shows.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Look {
   pub name:       Option<String>,
   pub details:    Option<String>,
   pub state:      Option<String>,
   pub large_text: Option<String>,
   pub image:      Option<String>,
   /// Start and end, in milliseconds since 1970.
   pub times:      Option<(u64, u64)>,
   /// Discord's `status_display_type`: 0 the app's name, 1 the state line, 2 the details line.
   pub display:    u8,
}

/// The RPC `SET_ACTIVITY` object for a "Listening to" activity.
#[must_use]
pub fn activity(look: &Look) -> String {
   let mut out = format!("{{\"type\":2,\"status_display_type\":{}", look.display.min(2));
   for (key, value) in [("name", &look.name), ("details", &look.details), ("state", &look.state)] {
      if let Some(value) = value {
         let _ = write!(out, ",\"{key}\":");
         json_string(value, &mut out);
      }
   }
   if look.image.is_some() || look.large_text.is_some() {
      out.push_str(",\"assets\":{");
      let mut first = true;
      for (key, value) in [("large_image", &look.image), ("large_text", &look.large_text)] {
         if let Some(value) = value {
            if !first {
               out.push(',');
            }
            first = false;
            let _ = write!(out, "\"{key}\":");
            json_string(value, &mut out);
         }
      }
      out.push('}');
   }
   if let Some((start, end)) = look.times {
      let _ = write!(out, ",\"timestamps\":{{\"start\":{start},\"end\":{end}}}");
   }
   out.push('}');
   out
}

/// Seconds between asks, kept between half a second and 300, as ms.
#[must_use]
pub fn poll_ms(seconds: f64) -> u32 {
   if !seconds.is_finite() {
      return 1000;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let ms = (seconds.clamp(0.5, 300.0) * 1000.0) as u32;
   ms
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn errors_leave_the_sign_in_token_out() {
      let url = api_url("http://music.local", "getNowPlaying", "me", "secret", "abc");
      let error = format!("Network(\"{url}: timed out\")");
      assert_eq!(without_address(&error, &url), "Network(\"http://music.local/rest/getNowPlaying: timed out\")");
      assert_eq!(without_address("Denied", "http://music.local"), "Denied");
   }

   fn track() -> Track {
      Track {
         id:           "t1".to_owned(),
         title:        "Song".to_owned(),
         artists:      vec!["A".to_owned(), "B".to_owned()],
         album:        "Record".to_owned(),
         album_artist: "A".to_owned(),
         duration:     200,
         minutes_ago:  1,
      }
   }

   #[test]
   fn md5_vectors() {
      assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
      assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
      assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
      // Subsonic's own example: password sesame, salt c19b2d.
      assert_eq!(md5_hex(b"sesamec19b2d"), "26719a1196d2a940705a59634eb18eab");
   }

   #[test]
   fn templates() {
      let track = track();
      assert_eq!(fill("%TRACK% by %ARTISTS% on %ALBUM%", &track), "Song by A, B on Record");
      assert_eq!(fill("%ARTIST%", &track), "A");
      assert_eq!(clip(""), None);
      assert_eq!(clip("x"), Some("x ".to_owned()));
      assert_eq!(clip(&"y".repeat(200)).map(|text| text.chars().count()), Some(128));
   }

   #[test]
   fn addresses() {
      assert_eq!(server(" http://localhost:4533/ "), Some("http://localhost:4533".to_owned()));
      assert_eq!(server("localhost:4533"), None);
      assert_eq!(server("https://"), None);
      let url = api_url("http://h", "getNowPlaying", "me you", "sesame", "c19b2d");
      assert_eq!(url, "http://h/rest/getNowPlaying?u=me%20you&t=26719a1196d2a940705a59634eb18eab&s=c19b2d&v=1.16.1&c=HaloCord&f=json");
      assert!(!url.contains("sesame"));
      assert_eq!(salt(1, 2).len(), 12);
      assert_ne!(salt(1, 2), salt(1, 3));
   }

   #[test]
   fn artwork() {
      assert_eq!(artwork_search("A & B", "Rec"), "https://itunes.apple.com/search?media=music&entity=album&limit=1&term=A%20%26%20B%20Rec");
      assert_eq!(bigger_artwork("https://x/100x100bb.jpg"), "https://x/512x512bb.jpg");
      assert_eq!(bigger_artwork("https://x/a.jpg"), "https://x/a.jpg");
   }

   #[test]
   fn activities() {
      let look = Look {
         name:       Some("Navidrome".to_owned()),
         details:    Some("Song \"1\"".to_owned()),
         state:      Some("A".to_owned()),
         large_text: Some("Record".to_owned()),
         image:      None,
         times:      Some((1000, 2000)),
         display:    1,
      };
      assert_eq!(
         activity(&look),
         r#"{"type":2,"status_display_type":1,"name":"Navidrome","details":"Song \"1\"","state":"A","assets":{"large_text":"Record"},"timestamps":{"start":1000,"end":2000}}"#
      );
      assert_eq!(activity(&Look::default()), r#"{"type":2,"status_display_type":0}"#);
      assert_eq!(poll_ms(0.2), 500);
      assert_eq!(poll_ms(1.0), 1000);
      assert_eq!(poll_ms(f64::NAN), 1000);
   }
}
