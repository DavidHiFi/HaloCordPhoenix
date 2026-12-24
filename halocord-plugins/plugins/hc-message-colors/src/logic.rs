//! Finding color codes in message text, kept apart from the host calls so it can be tested.

/// Which kinds of code to look for.
#[derive(Clone, Copy)]
pub struct Kinds {
   pub short_hex: bool,
   pub rgb:       bool,
   pub hsl:       bool,
}

/// A color code found in a message: the text as written and its ARGB value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
   pub text:  String,
   pub color: u32,
}

/// Every color code in `text`, in order, skipping ones inside links or code, without repeats, at
/// most `most`.
#[must_use]
pub fn find(text: &str, kinds: Kinds, most: usize) -> Vec<Found> {
   let mut found: Vec<Found> = Vec::new();
   let bytes = text.as_bytes();
   let mut at = 0;
   let mut in_code = false;
   while at < bytes.len() && found.len() < most {
      let byte = bytes[at];
      if byte == b'`' {
         in_code = !in_code;
         at += 1;
         continue;
      }
      if in_code || in_link(text, at) {
         at = text.ceil_char_boundary(at + 1);
         continue;
      }
      let hit = match byte {
         b'#' => hex(&text[at..], kinds.short_hex),
         b'r' | b'R' if kinds.rgb && word_start(bytes, at) => rgb(&text[at..]),
         b'h' | b'H' if kinds.hsl && word_start(bytes, at) => hsl(&text[at..]),
         _ => None,
      };
      match hit {
         Some((len, color)) => {
            let written = text[at..at + len].to_owned();
            if !found.iter().any(|seen| seen.text.eq_ignore_ascii_case(&written)) {
               found.push(Found {
                  text: written,
                  color,
               });
            }
            at += len;
         },
         None => at += text[at..].chars().next().map_or(1, char::len_utf8),
      }
   }
   found
}

fn word_start(bytes: &[u8], at: usize) -> bool {
   at == 0 || !bytes[at - 1].is_ascii_alphanumeric()
}

/// Whether `at` sits inside a word that is a link.
fn in_link(text: &str, at: usize) -> bool {
   // A wide space (a non-breaking or ideographic space) is more than one
   // byte, so the word starts past the whole character, not one byte in.
   let start = text[..at]
      .rfind(char::is_whitespace)
      .map_or(0, |space| space + text[space..].chars().next().map_or(1, char::len_utf8));
   let end = text[at..].find(char::is_whitespace).map_or(text.len(), |space| at + space);
   text[start..end].contains("://")
}

/// `#rgb` or `#rrggbb` (and `#rrggbbaa`), not followed by another letter or digit.
fn hex(text: &str, short: bool) -> Option<(usize, u32)> {
   let digits = text[1..].bytes().take_while(u8::is_ascii_hexdigit).count();
   let after = text.as_bytes().get(1 + digits);
   if after.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') {
      return None;
   }
   let code = &text[1..=digits];
   let value = u32::from_str_radix(code, 16).ok()?;
   let color = match digits {
      3 if short => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)
      },
      6 => 0xFF00_0000 | value,
      8 => (value & 0xFF) << 24 | value >> 8,
      _ => return None,
   };
   Some((1 + digits, color))
}

/// The numbers inside `name(...)` at the start of `text`, split on commas, spaces and slashes,
/// and the length up to and including the closing bracket.
fn call<'a>(text: &'a str, name: &str) -> Option<(usize, Vec<&'a str>)> {
   let head = text.get(..name.len() + 1)?;
   // `get`, not a slice: the name's end can sit inside a wide character.
   let named = head.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
   if !named || !head.ends_with('(') {
      return None;
   }
   let close = text.find(')')?;
   let inside = &text[name.len() + 1..close];
   if inside.len() > 40 {
      return None;
   }
   let parts =
      inside.split([',', ' ', '/']).map(str::trim).filter(|part| !part.is_empty()).collect();
   Some((close + 1, parts))
}

fn channel(part: &str) -> Option<u32> {
   let number: f64 = part.parse().ok()?;
   (0.0..=255.0).contains(&number).then(|| number.round() as u32)
}

fn alpha(part: &str) -> Option<u32> {
   let number: f64 = match part.strip_suffix('%') {
      Some(percent) => percent.parse::<f64>().ok()? / 100.0,
      None => part.parse().ok()?,
   };
   (0.0..=1.0).contains(&number).then(|| (number * 255.0).round() as u32)
}

/// `rgb(r, g, b)` or `rgba(r, g, b, a)`.
fn rgb(text: &str) -> Option<(usize, u32)> {
   let (len, parts, with_alpha) = match call(text, "rgba") {
      Some((len, parts)) => (len, parts, true),
      None => {
         let (len, parts) = call(text, "rgb")?;
         (len, parts, false)
      },
   };
   if parts.len() != if with_alpha { 4 } else { 3 } {
      return None;
   }
   let (r, g, b) = (channel(parts[0])?, channel(parts[1])?, channel(parts[2])?);
   let a = if with_alpha { alpha(parts[3])? } else { 255 };
   Some((len, a << 24 | r << 16 | g << 8 | b))
}

/// `hsl(h, s%, l%)`.
fn hsl(text: &str) -> Option<(usize, u32)> {
   let (len, parts) = call(text, "hsl")?;
   if parts.len() != 3 {
      return None;
   }
   let hue: f64 = parts[0].trim_end_matches('°').trim_end_matches("deg").parse().ok()?;
   let percent = |part: &str| -> Option<f64> {
      let value: f64 = part.trim_end_matches('%').parse().ok()?;
      (0.0..=100.0).contains(&value).then_some(value / 100.0)
   };
   let (s, l) = (percent(parts[1])?, percent(parts[2])?);
   let (r, g, b) = hsl_to_rgb(hue.rem_euclid(360.0), s, l);
   Some((len, 0xFF00_0000 | r << 16 | g << 8 | b))
}

fn hsl_to_rgb(hue: f64, s: f64, l: f64) -> (u32, u32, u32) {
   let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
   let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
   let m = l - chroma / 2.0;
   let (r, g, b) = match hue {
      h if h < 60.0 => (chroma, x, 0.0),
      h if h < 120.0 => (x, chroma, 0.0),
      h if h < 180.0 => (0.0, chroma, x),
      h if h < 240.0 => (0.0, x, chroma),
      h if h < 300.0 => (x, 0.0, chroma),
      _ => (chroma, 0.0, x),
   };
   let to = |value: f64| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u32;
   (to(r), to(g), to(b))
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Kinds = Kinds {
      short_hex: true,
      rgb:       true,
      hsl:       true,
   };

   fn colors(text: &str) -> Vec<u32> {
      find(text, ALL, 10).into_iter().map(|found| found.color).collect()
   }

   #[test]
   fn hex_codes() {
      assert_eq!(colors("use #FF0042 here"), vec![0xFFFF_0042]);
      assert_eq!(colors("#39f"), vec![0xFF33_99FF]);
      assert_eq!(colors("#ff004280"), vec![0x80FF_0042]);
      assert!(colors("#ff00 #general #12345g").is_empty());
      let long_only = Kinds {
         short_hex: false,
         ..ALL
      };
      assert!(find("#39f", long_only, 10).is_empty());
   }

   #[test]
   fn functions() {
      assert_eq!(colors("rgb(255, 0, 66)"), vec![0xFFFF_0042]);
      assert_eq!(colors("RGBA(0 0 0 / 0.5)"), vec![0x8000_0000]);
      assert_eq!(colors("hsl(0, 100%, 50%)"), vec![0xFFFF_0000]);
      assert_eq!(colors("hsl(120deg 100% 25%)"), vec![0xFF00_8000]);
      assert!(colors("rgb(300, 0, 0) hsl(1, 2) grgb(1,2,3)").is_empty());
   }

   #[test]
   fn wide_spaces() {
      // Non-breaking and ideographic spaces are more than one byte: a word
      // starting after one must not slice in the middle of the character.
      assert_eq!(colors("\u{a0}#fff"), vec![0xFFFF_FFFF]);
      assert_eq!(colors("\u{3000}rgb(255, 0, 66)"), vec![0xFFFF_0042]);
      assert_eq!(colors("see\u{a0}https://example.com/#fff and #000"), vec![0xFF00_0000]);
      assert_eq!(colors("see\u{202f}https://example.com/#fff and #000"), vec![0xFF00_0000]);
   }

   #[test]
   fn any_text_is_safe() {
      // A fixed pseudo-random sweep of color-ish text with wide spaces, emoji
      // and backticks: finding colors in any of it must never panic.
      let alphabet: Vec<char> =
         "ab #`rgbhsl(),.%/0123456789\u{a0}\u{3000}\u{1f600}\u{e9}\tdeg".chars().collect();
      let mut seed = 1_234_567_89_u64;
      for _ in 0..2000 {
         let mut text = String::new();
         for _ in 0..seed % 48 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            text.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
         }
         assert!(find(&text, ALL, 8).len() <= 8);
      }
   }

   #[test]
   fn skips_links_code_and_repeats() {
      assert!(colors("https://example.com/#fff `#000`").is_empty());
      assert_eq!(colors("#fff and #FFF and #000").len(), 2);
      assert_eq!(find("#111 #222 #333", ALL, 2).len(), 2);
   }
}
