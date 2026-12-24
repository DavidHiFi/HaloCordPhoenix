//! GIF maker's logic: the subcommands' names, the JSON Discord's upload and send take, which picture
//! of a message the editor opens, and where its fonts come from.

/// The fewest and most pictures one GIF takes, one subcommand each.
pub const FEWEST: u32 = 2;
pub const MOST: u32 = 10;

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", letter as u32)),
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The body of `POST /channels/{id}/attachments` for one file.
#[must_use]
pub fn upload_request(filename: &str, size: usize) -> String {
   format!("{{\"files\":[{{\"id\":\"0\",\"filename\":{},\"file_size\":{size}}}]}}", quoted(filename))
}

/// The body of `POST /channels/{id}/messages` with the uploaded file and `text`.
#[must_use]
pub fn message_body(text: &str, filename: &str, uploaded_filename: &str, nonce: u64) -> String {
   format!(
      "{{\"content\":{},\"nonce\":\"{nonce}\",\"attachments\":[{{\"id\":\"0\",\"filename\":{},\
       \"uploaded_filename\":{}}}]}}",
      quoted(text),
      quoted(filename),
      quoted(uploaded_filename)
   )
}

/// The API path that throws away an upload no message took, each part of its stored name
/// percent-encoded.
#[must_use]
pub fn discard_path(uploaded_filename: &str) -> String {
   let parts: Vec<String> = uploaded_filename
      .split('/')
      .map(|part| {
         part
            .bytes()
            .map(|byte| {
               if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                  char::from(byte).to_string()
               } else {
                  format!("%{byte:02X}")
               }
            })
            .collect()
      })
      .collect();
   format!("/attachments/{}", parts.join("/"))
}

/// The number of pictures subcommand `name` takes, from its path.
#[must_use]
pub fn count(path: &[String]) -> Option<u32> {
   let count: u32 = path.first()?.parse().ok()?;
   (FEWEST..=MOST).contains(&count).then_some(count)
}

/// `bytes` as a size people read.
#[must_use]
pub fn size(bytes: usize) -> String {
   if bytes >= 1 << 20 {
      #[expect(clippy::cast_precision_loss, reason = "shown to one decimal")]
      let megabytes = bytes as f64 / f64::from(1u32 << 20);
      format!("{megabytes:.1} MB")
   } else {
      format!("{} KB", bytes.div_ceil(1024))
   }
}

/// The smallest and largest side the editor makes.
pub const LEAST_SIDE: u32 = 32;
pub const MOST_SIDE: u32 = 1024;

/// A typed side as whole pixels within the editor's limits. Nothing typed is the least.
#[must_use]
pub fn side(typed: &str) -> u32 {
   let value = typed.trim().parse::<f64>().unwrap_or(0.0);
   if !value.is_finite() {
      return LEAST_SIDE;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let whole = value.round().clamp(f64::from(LEAST_SIDE), f64::from(MOST_SIDE)) as u32;
   whole
}

/// An address split into its scheme and host, its path, and its query with the `?`.
fn parts(url: &str) -> Option<(&str, &str, &str)> {
   let url = url.split('#').next()?;
   let host_at = url.find("://")? + 3;
   let path_at = url[host_at..].find(['/', '?']).map_or(url.len(), |at| host_at + at);
   let query_at = url[path_at..].find('?').map_or(url.len(), |at| path_at + at);
   Some((&url[..path_at], &url[path_at..query_at], &url[query_at..]))
}

fn host(origin: &str) -> &str {
   origin.split_once("://").map_or("", |(_, host)| host)
}

/// Whether `host` is `site` or under it.
fn on_site(host: &str, site: &str) -> bool {
   host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// The end of the address's path, like "gif", in lower case.
#[must_use]
pub fn extension(url: &str) -> Option<String> {
   let (_, path, _) = parts(url)?;
   let file = path.rsplit('/').next()?;
   file.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase())
}

/// Whether the address names a GIF.
#[must_use]
pub fn is_gif(url: &str) -> bool {
   extension(url).as_deref() == Some("gif")
}

/// Whether an attachment of this type can go in the editor: a picture GifMaker takes. It took
/// videos too, which a plugin has no way to read.
#[must_use]
pub fn takes(content_type: &str) -> bool {
   ["image/png", "image/jpeg", "image/jpg", "image/webp", "image/gif"]
      .iter()
      .any(|kind| content_type.starts_with(kind))
}

/// The first link to a GIF in a message's words.
#[must_use]
pub fn linked_gif(text: &str) -> Option<String> {
   text.split_whitespace().find_map(|word| {
      let from = word.find("https://").or_else(|| word.find("http://"))?;
      let link = word[from..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\'']);
      is_gif(link).then(|| link.to_owned())
   })
}

/// The address behind Discord's proxy for outside pictures, or `url` itself.
fn unproxied(url: &str) -> String {
   let Some((origin, path, _)) = parts(url) else {
      return url.to_owned();
   };
   let name = host(origin);
   if !name.starts_with("images-ext-") || !on_site(name, "discordapp.net") {
      return url.to_owned();
   }
   // /external/<hash>/<scheme>/<host and path>, with a query in between when there was one.
   let mut pieces = path.trim_start_matches('/').splitn(4, '/');
   let (Some("external"), Some(_), Some(scheme @ ("http" | "https")), Some(rest)) =
      (pieces.next(), pieces.next(), pieces.next(), pieces.next())
   else {
      return url.to_owned();
   };
   format!("{scheme}://{rest}")
}

/// The address of the moving GIF for a Tenor or Giphy video, when their naming gives it.
fn provider_gif(url: &str) -> Option<String> {
   let (origin, path, query) = parts(url)?;
   let name = host(origin);
   let mut folders: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
   if on_site(name, "tenor.com") {
      let file = folders.pop()?;
      let id = folders.pop()?;
      let file = file.strip_suffix(".mp4").or_else(|| file.strip_suffix(".MP4"))?;
      // Tenor picks the kind of file by the end of the id.
      let id = match (id.strip_suffix("Po"), id.strip_suffix("P1")) {
         (Some(start), _) => format!("{start}d"),
         (_, Some(start)) => format!("{start}AM"),
         _ => return None,
      };
      let before: String = folders.iter().map(|part| format!("/{part}")).collect();
      return Some(format!("{origin}{before}/{id}/{file}.gif{query}"));
   }
   if on_site(name, "giphy.com") {
      let id = folders.pop()?.rsplit('-').next()?;
      if id.len() >= 10 && id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
         return Some(format!("https://i.giphy.com/{id}.gif"));
      }
   }
   None
}

/// `url` without what makes Discord send a smaller or still copy.
fn full_copy(url: &str) -> String {
   let Some((origin, path, query)) = parts(url) else {
      return url.to_owned();
   };
   let name = host(origin);
   if !["discord.com", "discord.net", "discord.gg", "discordapp.com", "discordapp.net"]
      .iter()
      .any(|site| on_site(name, site))
   {
      return url.to_owned();
   }
   let kept: Vec<&str> = query
      .trim_start_matches('?')
      .split('&')
      .filter(|pair| {
         let key = pair.split('=').next().unwrap_or_default();
         !matches!(key, "" | "format" | "animated" | "width" | "height")
      })
      .collect();
   if kept.is_empty() { format!("{origin}{path}") } else { format!("{origin}{path}?{}", kept.join("&")) }
}

/// Where to fetch the picture at `url` from. None for a video with no GIF to take instead.
#[must_use]
pub fn source(url: &str) -> Option<String> {
   if is_gif(url) {
      return Some(full_copy(url));
   }
   let real = unproxied(url);
   if let Some(gif) = provider_gif(&real) {
      return Some(gif);
   }
   if matches!(extension(&real).as_deref(), Some("mp4" | "webm" | "mov" | "m4v")) {
      return None;
   }
   Some(full_copy(url))
}

/// Whether `name` is a font name safe to put in an address.
#[must_use]
pub fn font_name(name: &str) -> bool {
   !name.is_empty()
      && name.len() <= 100
      && name.chars().all(|letter| letter.is_ascii_alphanumeric() || " -_'".contains(letter))
}

/// Google Fonts' style sheet for `family`. Arial isn't there; Arimo has the same letter widths.
#[must_use]
pub fn font_sheet(family: &str) -> String {
   let family = if family == "Arial" { "Arimo" } else { family };
   format!(
      "https://fonts.googleapis.com/css2?family={}&display=swap",
      family.replace(' ', "+").replace('\'', "%27")
   )
}

/// The font file a style sheet names.
#[must_use]
pub fn font_file(sheet: &str) -> Option<&str> {
   let from = sheet.find("url(https://fonts.gstatic.com/")? + 4;
   let length = sheet[from..].find(')')?;
   Some(&sheet[from..from + length])
}

/// `width` by `height` shrunk to fit inside `wide` by `tall`, for the preview.
#[must_use]
pub fn shown(width: u32, height: u32, wide: u32, tall: u32) -> (u32, u32) {
   let (width, height) = (width.max(1), height.max(1));
   if width <= wide && height <= tall {
      return (width, height);
   }
   if u64::from(width) * u64::from(tall) >= u64::from(height) * u64::from(wide) {
      (wide, (height * wide / width).max(1))
   } else {
      ((width * tall / height).max(1), tall)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_bodies() {
      assert_eq!(upload_request("a.gif", 12), "{\"files\":[{\"id\":\"0\",\"filename\":\"a.gif\",\"file_size\":12}]}");
      assert_eq!(
         message_body("hi \"x\"", "a.gif", "u/1/a.gif", 9),
         "{\"content\":\"hi \\\"x\\\"\",\"nonce\":\"9\",\"attachments\":[{\"id\":\"0\",\"filename\":\"a.gif\",\
          \"uploaded_filename\":\"u/1/a.gif\"}]}"
      );
   }

   #[test]
   fn reads_counts() {
      assert_eq!(count(&["3".to_owned()]), Some(3));
      assert_eq!(count(&["1".to_owned()]), None);
      assert_eq!(count(&["11".to_owned()]), None);
      assert_eq!(count(&[]), None);
   }

   #[test]
   fn sizes() {
      assert_eq!(size(2000), "2 KB");
      assert_eq!(size(3 << 20), "3.0 MB");
   }

   #[test]
   fn keeps_sides_in_range() {
      assert_eq!(side(""), 32);
      assert_eq!(side("9999"), 1024);
      assert_eq!(side(" 300 "), 300);
      assert_eq!(side("x"), 32);
      assert_eq!(shown(1024, 512, 320, 320), (320, 160));
      assert_eq!(shown(100, 90, 320, 320), (100, 90));
   }

   #[test]
   fn finds_linked_gifs() {
      let link = Some("https://a.example/b.gif".to_owned());
      assert_eq!(linked_gif("look (https://a.example/b.gif), ha"), link);
      assert_eq!(linked_gif("https://a.example/b.gif."), link);
      assert_eq!(linked_gif("https://a.example/b.png"), None);
   }

   #[test]
   fn finds_the_source() {
      let from = |url: &str| source(url).unwrap_or_default();
      assert_eq!(
         from("https://media.tenor.com/abcAAAPo/cat.mp4"),
         "https://media.tenor.com/abcAAAd/cat.gif"
      );
      assert_eq!(
         from("https://images-ext-1.discordapp.net/external/h4sh/https/media.tenor.com/abcAAAPo/cat.mp4"),
         "https://media.tenor.com/abcAAAd/cat.gif"
      );
      assert_eq!(from("https://giphy.com/gifs/cat-l0HlBO7eyXzSZkJri"), "https://i.giphy.com/l0HlBO7eyXzSZkJri.gif");
      assert_eq!(
         from("https://media.discordapp.net/attachments/1/2/a.webp?ex=1&is=2&format=png&width=90"),
         "https://media.discordapp.net/attachments/1/2/a.webp?ex=1&is=2"
      );
      assert_eq!(source("https://cdn.discordapp.com/attachments/1/2/a.mp4?ex=1"), None);
      assert_eq!(from("https://notdiscord.com/a.png?width=9"), "https://notdiscord.com/a.png?width=9");
   }

   #[test]
   fn reads_fonts() {
      assert!(font_name("Open Sans"));
      assert!(!font_name("a&b"));
      assert!(font_sheet("Arial").contains("family=Arimo&"));
      let sheet = "src: url(https://fonts.gstatic.com/s/a.ttf) format('truetype');";
      assert_eq!(font_file(sheet), Some("https://fonts.gstatic.com/s/a.ttf"));
   }
}
