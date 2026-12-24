//! Better GIF Alt Text rules, std only: the alt text a GIF gets from its address.

/// Undoes `%XX` escapes. Text that does not decode to UTF-8 is kept as it was.
fn unescape(text: &str) -> String {
   let bytes = text.as_bytes();
   let mut out = Vec::with_capacity(bytes.len());
   let mut at = 0;
   while at < bytes.len() {
      let hex = |b: u8| (b as char).to_digit(16);
      if bytes[at] == b'%'
         && let (Some(Some(high)), Some(Some(low))) = (bytes.get(at + 1).map(|&b| hex(b)), bytes.get(at + 2).map(|&b| hex(b)))
      {
         #[expect(clippy::cast_possible_truncation, reason = "two hex digits fit a byte")]
         out.push((high * 16 + low) as u8);
         at += 3;
      } else {
         out.push(bytes[at]);
         at += 1;
      }
   }
   String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Whether an address or file name ends in `.gif`, before any query.
pub fn gif_name(text: &str) -> bool {
   let path = text.split(['?', '#']).next().unwrap_or_default();
   path.len() >= 4 && path[path.len() - 4..].eq_ignore_ascii_case(".gif")
}

/// Whether the alt text is still Discord's plain one: none, empty or "GIF".
pub fn plain(alt: Option<&str>) -> bool {
   alt.is_none_or(|alt| alt.trim().is_empty() || alt == "GIF")
}

/// "GIF - " and the words of the file name: digits and the extension gone, split on commas,
/// dashes, underscores and spaces, at most 20 words and 300 characters. None when no word is left.
pub fn alt(url: &str) -> Option<String> {
   let path = url.split(['?', '#']).next().unwrap_or_default();
   let path = unescape(path);
   let mut file = path.rsplit('/').next().unwrap_or_default().to_owned();
   let lower = file.to_ascii_lowercase();
   for ext in [".gif", ".mp4", ".webm", ".webp"] {
      if lower.ends_with(ext) {
         file.truncate(file.len() - ext.len());
         break;
      }
   }
   let file: String = file.chars().filter(|c| !c.is_ascii_digit()).collect();
   let words: Vec<&str> = file.split([',', '-', '_', ' ']).filter(|word| !word.is_empty()).take(20).collect();
   if words.is_empty() {
      return None;
   }
   let mut name = words.join(" ");
   if name.chars().count() > 300 {
      name = name.chars().take(300).collect::<String>() + "...";
   }
   Some(format!("GIF - {name}"))
}

/// `text` as a JSON string.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_from_addresses() {
      assert_eq!(alt("https://media.tenor.com/abc/happy-cat-dance-12345.gif?x=1").as_deref(), Some("GIF - happy cat dance"));
      assert_eq!(alt("https://cdn.example/a/Party_Time%20now.MP4").as_deref(), Some("GIF - Party Time now"));
      assert_eq!(alt("https://cdn.example/a/123456.gif"), None);
      assert_eq!(alt(""), None);
      let long = format!("https://x/{}.gif", ["word"; 30].join("-"));
      assert_eq!(alt(&long).unwrap().split(' ').count(), 22);
   }

   #[test]
   fn spots_gifs_and_plain_alts() {
      assert!(gif_name("a/b/funny.GIF?size=4"));
      assert!(!gif_name("a/b/funny.png"));
      assert!(plain(None) && plain(Some("GIF")) && plain(Some(" ")));
      assert!(!plain(Some("a cat")));
   }

   #[test]
   fn quotes() {
      assert_eq!(quote("GIF - a \"b\"\\"), "\"GIF - a \\\"b\\\"\\\\\"");
      assert_eq!(quote("\u{1}"), "\"\\u0001\"");
   }

   #[test]
   fn bad_escapes_stay() {
      assert_eq!(unescape("a%zzb%41"), "a%zzbA");
      assert_eq!(unescape("%ff"), "%ff");
   }
}
