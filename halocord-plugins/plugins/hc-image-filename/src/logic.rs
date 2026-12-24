//! Image Filename's logic: which links count as pictures, and what each is called.
//! A port of the original's title rule: GIF hosts and (when set) everything show the
//! full link, other pictures show just the file name at the link's end.

/// A picture found in a message: its file name when Discord sent one (attachments), the
/// link it is shown from, and whether it came from a link preview (embed).
pub type Picture = (Option<String>, String, bool);

/// File endings that mark a link as a picture.
const ENDINGS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "avif"];

/// Whether `host` is a GIF host whose links have no meaningful file name.
#[must_use]
pub fn gif_host(host: &str) -> bool {
   let host = host.to_ascii_lowercase();
   ["tenor.com", "giphy.com", "imgur.com"]
      .iter()
      .any(|name| host == *name || host.ends_with(&format!(".{name}")))
}

/// Splits `url` into its host and its path, without the query or fragment.
fn split(url: &str) -> Option<(&str, &str)> {
   let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
   let (host, path) = after_scheme.split_once('/').unwrap_or((after_scheme, ""));
   let path = path.split(['?', '#']).next().unwrap_or(path);
   Some((host, path))
}

/// Whether `path` ends in a picture ending.
fn picture_path(path: &str) -> bool {
   let lower = path.to_ascii_lowercase();
   ENDINGS.iter().any(|ending| lower.ends_with(&format!(".{ending}")))
}

/// What a picture link is called: the full link for GIF hosts and when `show_full` is
/// set, else the last piece of its path. None when the link is not a picture.
#[must_use]
pub fn title(url: &str, show_full: bool) -> Option<String> {
   let (host, path) = split(url)?;
   let is_gif = gif_host(host);
   if !is_gif && !picture_path(path) {
      return None;
   }
   if is_gif || show_full {
      return Some(url.to_owned());
   }
   let name = path.rsplit('/').next().unwrap_or_default();
   (!name.is_empty()).then(|| name.to_owned())
}

/// The lines shown under a message: file names for attachments (their full link when
/// `show_full` is set), titles for the rest, each once, in order. Only pictures get a
/// line, as in the original; an attachment's own file name stands in for the link's
/// last piece, never for a GIF host's full link.
#[must_use]
pub fn lines(pictures: &[Picture], show_full: bool) -> Vec<String> {
   let mut out: Vec<String> = Vec::new();
   for (filename, url, _) in pictures {
      let is_gif = split(url).is_some_and(|(host, _)| gif_host(host));
      let line = title(url, show_full).map(|titled| {
         if show_full || is_gif {
            titled
         } else {
            filename
               .as_deref()
               .filter(|name| !name.is_empty())
               .map_or(titled, ToOwned::to_owned)
         }
      });
      if let Some(line) = line
         && !out.contains(&line)
      {
         out.push(line);
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_plain_pictures() {
      let url = "https://cdn.discordapp.com/attachments/1/2/cat.png?ex=abc";
      assert_eq!(title(url, false).as_deref(), Some("cat.png"));
      assert_eq!(title(url, true).as_deref(), Some(url));
      assert_eq!(title("https://x.test/a/b/PHOTO.JPG", false).as_deref(), Some("PHOTO.JPG"));
   }

   #[test]
   fn gif_hosts_always_show_the_link() {
      for url in [
         "https://media.tenor.com/abc/cat.gif",
         "https://tenor.com/view/cat-123",
         "https://media.giphy.com/media/x/giphy.gif",
         "https://imgur.com/a/abcd",
      ] {
         assert_eq!(title(url, false).as_deref(), Some(url), "{url}");
      }
   }

   #[test]
   fn non_pictures_have_no_title() {
      assert_eq!(title("https://x.test/file.zip", false), None);
      assert_eq!(title("https://x.test/page.html", false), None);
      assert_eq!(title("https://x.test/", false), None);
      assert_eq!(title("not a link", false), None);
   }

   #[test]
   fn lines_prefer_names_and_dedupe() {
      let pictures = vec![
         (Some("cat.png".to_owned()), "https://x.test/other.png".to_owned(), false),
         (None, "https://x.test/other.png".to_owned(), true),
         (None, "https://x.test/file.zip".to_owned(), true),
      ];
      assert_eq!(lines(&pictures, false), vec!["cat.png".to_owned(), "other.png".to_owned()]);
   }
}
