//! When a paste is a bare link, with no Sunbird calls, so it tests on the host.

/// `pasted` as the link to paste in place of a masked one, or `None` when it is
/// not one link. With `trim`, spaces and line breaks around it go.
#[must_use]
pub fn link(pasted: &str, trim: bool) -> Option<&str> {
   let link = pasted.trim();
   let (scheme, rest) = link.split_once("://")?;
   if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
      || link.contains(|character: char| character.is_whitespace() || character.is_control())
   {
      return None;
   }

   let authority = rest.split(['/', '?', '#']).next()?;
   let host = authority.rsplit('@').next()?;
   if host.starts_with(':') || host.is_empty() || link.contains(['<', '>', '\\']) {
      return None;
   }

   Some(if trim { link } else { pasted })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn bare_links_pass() {
      assert_eq!(link("https://a.b/c?d=e", true), Some("https://a.b/c?d=e"));
      assert_eq!(link("http://x.y", true), Some("http://x.y"));
      assert_eq!(link("  https://a.b\n", true), Some("https://a.b"));
      assert_eq!(link("HTTPS://example.com", true), Some("HTTPS://example.com"));
      assert_eq!(link("http://[::1]:8080/", true), Some("http://[::1]:8080/"));
   }

   #[test]
   fn trim_off_preserves_clipboard_text() {
      let pasted = "  hTtP://example.com/path\r\n";
      assert_eq!(link(pasted, false), Some(pasted));
   }

   #[test]
   fn other_text_does_not() {
      assert_eq!(link("see https://a.b", true), None);
      assert_eq!(link("https://", true), None);
      assert_eq!(link("ftp://a.b", true), None);
      assert_eq!(link("plain words", true), None);
      assert_eq!(link("https:///path", true), None);
      assert_eq!(link("https://?query", true), None);
      assert_eq!(link("https://#fragment", true), None);
      assert_eq!(link("http://user@:80", true), None);
      assert_eq!(link("https://a.b https://c.d", false), None);
      assert_eq!(link("https://a.b\0", true), None);
      assert_eq!(link("https://a.b>", true), None);
   }
}
