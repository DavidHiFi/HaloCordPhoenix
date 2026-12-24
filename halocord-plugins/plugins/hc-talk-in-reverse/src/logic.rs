/// Reverses a message. With `keep_whole`, mentions, custom emoji, timestamps and links stay
/// readable: each one moves as a single piece instead of being spelt backwards.
pub fn reverse(text: &str, keep_whole: bool) -> String {
   if !keep_whole {
      return text.chars().rev().collect();
   }
   let mut pieces: Vec<&str> = Vec::new();
   let mut rest = text;
   while !rest.is_empty() {
      let len = whole_piece(rest).unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
      let (piece, tail) = rest.split_at(len);
      pieces.push(piece);
      rest = tail;
   }
   pieces.into_iter().rev().collect()
}

/// Length of a piece at the start of `text` that must not be reversed.
fn whole_piece(text: &str) -> Option<usize> {
   if text.starts_with('<') {
      let end = text.find('>')?;
      let inner = &text[1..end];
      let tagged = inner.starts_with('@')
         || inner.starts_with('#')
         || inner.starts_with(':')
         || inner.starts_with("a:")
         || inner.starts_with("t:")
         || inner.starts_with("http");
      return (tagged && !inner.contains(char::is_whitespace)).then_some(end + 1);
   }
   if text.starts_with("https://") || text.starts_with("http://") {
      return Some(text.find(char::is_whitespace).unwrap_or(text.len()));
   }
   None
}

#[cfg(test)]
mod tests {
   use super::reverse;

   #[test]
   fn plain() {
      assert_eq!(reverse("hello", false), "olleh");
      assert_eq!(reverse("hello", true), "olleh");
   }

   #[test]
   fn emoji_stays_one_char() {
      assert_eq!(reverse("a😀b", false), "b😀a");
   }

   #[test]
   fn mentions_and_links_whole() {
      assert_eq!(reverse("hi <@123> ok", true), "ko <@123> ih");
      assert_eq!(reverse("see https://x.com/a", true), "https://x.com/a ees");
      assert_eq!(reverse("<:cat:42>!", true), "!<:cat:42>");
   }

   #[test]
   fn stray_bracket_is_text() {
      assert_eq!(reverse("a < b", true), "b < a");
   }
}
