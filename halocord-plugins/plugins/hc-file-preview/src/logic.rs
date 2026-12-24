//! Which viewer a file opens in, kept free of the SDK so it tests on the host.
//!
//! The web original drew the viewer inside Discord in a pop-up frame over the
//! chat. Phoenix has no page to draw in, so the viewer opens in the browser
//! instead, at the same three viewer addresses.

const GOOGLE_EXTENSIONS: [&str; 1] = [".pdf"];
const OFFICE_EXTENSIONS: [&str; 7] = [".ppt", ".pptx", ".doc", ".docx", ".xls", ".xlsx", ".odt"];
const OBJECT_EXTENSIONS: [&str; 6] = [".stl", ".obj", ".vf", ".vsj", ".vsb", ".3mf"];

/// Files over this size (10 MB) may fail in the viewer, as the original warned.
pub const TOO_BIG: u64 = 10_485_760;

/// The viewer page for `url` and whether the file is over the size the viewer
/// struggles with, or none when no viewer takes the file's ending. A query or
/// fragment on the link does not hide the ending.
#[must_use]
pub fn viewer(url: &str, force_google: bool, size: Option<u64>) -> Option<(String, bool)> {
   let clean = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
   let view = if OBJECT_EXTENSIONS.iter().any(|ext| clean.ends_with(ext)) {
      format!("https://www.viewstl.com/?embedded&url={}", encode(url))
   } else if GOOGLE_EXTENSIONS.iter().any(|ext| clean.ends_with(ext)) || force_google && OFFICE_EXTENSIONS.iter().any(|ext| clean.ends_with(ext)) {
      format!("https://drive.google.com/viewerng/viewer?embedded=true&url={}", encode(url))
   } else if OFFICE_EXTENSIONS.iter().any(|ext| clean.ends_with(ext)) {
      format!("https://view.officeapps.live.com/op/view.aspx?src={}", encode(url))
   } else {
      return None;
   };
   Some((view, size.is_some_and(|bytes| bytes > TOO_BIG)))
}

/// `text` ready to sit inside another address's query.
fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'/' => out.push(byte as char),
         _ => out += &format!("%{byte:02X}"),
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn picks_viewers_by_ending() {
      let pdf = viewer("https://cdn.example/a.PDF?ex=1", false, None).unwrap();
      assert!(pdf.0.starts_with("https://drive.google.com/viewerng/viewer?embedded=true&url="));
      assert!(!pdf.1);
      let office = viewer("https://cdn.example/report.docx", false, None).unwrap();
      assert!(office.0.starts_with("https://view.officeapps.live.com/op/view.aspx?src="));
      let forced = viewer("https://cdn.example/report.docx", true, None).unwrap();
      assert!(forced.0.starts_with("https://drive.google.com/viewerng/viewer?embedded=true&url="));
      let model = viewer("https://cdn.example/part.stl", true, None).unwrap();
      assert!(model.0.starts_with("https://www.viewstl.com/?embedded&url="));
      assert_eq!(viewer("https://cdn.example/notes.txt", true, None), None);
   }

   #[test]
   fn warns_over_ten_megabytes() {
      assert!(viewer("https://x/a.pdf", false, Some(TOO_BIG + 1)).unwrap().1);
      assert!(!viewer("https://x/a.pdf", false, Some(TOO_BIG)).unwrap().1);
      assert!(!viewer("https://x/a.pdf", false, None).unwrap().1);
   }
}
