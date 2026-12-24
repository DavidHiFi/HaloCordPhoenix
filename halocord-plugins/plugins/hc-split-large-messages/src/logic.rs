/// Where a long message may be cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
   Newlines,
   Spaces,
   Characters,
}

/// Discord counts message length in UTF-16 units, as JavaScript does.
pub fn length(text: &str) -> usize {
   text.encode_utf16().count()
}

/// Splits `content` into pieces of at most `limit` UTF-16 units, preferring to cut after a line
/// break (or a space) the way the original does. A two-unit character stays whole even if
/// `limit` is one. A zero limit returns no chunks.
#[must_use]
pub fn split(content: &str, limit: usize, mode: Mode) -> Vec<String> {
   if limit == 0 {
      return Vec::new();
   }
   let mut chunks = Vec::new();
   let mut rest = content;
   while !rest.is_empty() {
      let mut units = 0;
      let fits = rest.char_indices().find_map(|(index, ch)| {
         units += ch.len_utf16();
         (units > limit).then(|| if index == 0 { ch.len_utf8() } else { index })
      });
      let Some(fits) = fits else {
         chunks.push(rest.to_owned());
         break;
      };
      let head = &rest[..fits];
      let boundary = |mark: char| head.rfind(mark).filter(|&at| at > 0).map(|at| at + 1);
      let cut = match mode {
         Mode::Characters => fits,
         Mode::Spaces => boundary(' ').unwrap_or(fits),
         Mode::Newlines => boundary('\n').or_else(|| boundary(' ')).unwrap_or(fits),
      };
      chunks.push(rest[..cut].to_owned());
      rest = &rest[cut..];
   }
   chunks
}

/// The JSON body that sends `content` as a message.
pub fn message_body(content: &str) -> String {
   let mut out = String::with_capacity(content.len() + 16);
   out.push_str("{\"content\":\"");
   for ch in content.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push_str("\"}");
   out
}

/// Seconds to wait from a rate limit reply (`{"retry_after": 4.2, ...}`).
pub fn retry_after(body: &str) -> Option<f64> {
   let at = body.find("\"retry_after\"")? + "\"retry_after\"".len();
   let rest = body[at..].trim_start().strip_prefix(':')?.trim_start();
   let end = rest.find(|ch: char| !(ch.is_ascii_digit() || ch == '.')).unwrap_or(rest.len());
   rest[..end].parse().ok()
}

#[cfg(test)]
mod tests {
   use super::{
      Mode,
      length,
      message_body,
      retry_after,
      split,
   };

   #[test]
   fn short_stays_whole() {
      assert_eq!(split("hi", 10, Mode::Newlines), vec!["hi"]);
   }

   #[test]
   fn prefers_newlines_then_spaces() {
      assert_eq!(split("aaa\nbbb ccc", 8, Mode::Newlines), vec!["aaa\n", "bbb ccc"]);
      assert_eq!(split("aaa bbb ccc", 8, Mode::Newlines), vec!["aaa bbb ", "ccc"]);
      assert_eq!(split("aaa bbb ccc", 8, Mode::Spaces), vec!["aaa bbb ", "ccc"]);
      assert_eq!(split("abcdefghij", 4, Mode::Newlines), vec!["abcd", "efgh", "ij"]);
      assert_eq!(split("abc def", 4, Mode::Characters), vec!["abc ", "def"]);
   }

   #[test]
   fn keeps_original_boundary_rules() {
      assert_eq!(split("a\nb\nc d!", 7, Mode::Newlines), ["a\nb\n", "c d!"]);
      assert_eq!(split("a\nb\nc d!", 7, Mode::Spaces), ["a\nb\nc ", "d!"]);
      assert_eq!(split("a\nb\nc d!", 7, Mode::Characters), ["a\nb\nc d", "!"]);
      assert_eq!(split("\nabc\ndef", 4, Mode::Newlines), ["\nabc", "\ndef"]);
      assert_eq!(split(" abc def", 4, Mode::Spaces), [" abc", " def"]);
      assert_eq!(split("ab\r\ncd", 4, Mode::Newlines), ["ab\r\n", "cd"]);
      assert_eq!(split("a\nb ", 4, Mode::Newlines), ["a\nb "]);
   }

   #[test]
   fn keeps_emoji_whole_at_discord_limits() {
      for limit in [2000, 4000] {
         for mode in [Mode::Newlines, Mode::Spaces, Mode::Characters] {
            let prefix = "a".repeat(limit - 1);
            let tail = "😀e\u{301}👩\u{200d}💻 \r\n";
            let text = format!("{prefix}{tail}");
            assert_eq!(split(&text, limit, mode), [prefix.as_str(), tail]);

            let prefix = "a".repeat(limit - 2);
            let first = format!("{prefix}😀");
            let text = format!("{first}b");
            assert_eq!(split(&text, limit, mode), [first.as_str(), "b"]);
         }
      }
   }

   #[test]
   fn handles_empty_input_and_tiny_limits() {
      assert!(split("", 2000, Mode::Newlines).is_empty());
      assert!(split("😀", 0, Mode::Newlines).is_empty());
      assert_eq!(split("😀é😀", 1, Mode::Newlines), ["😀", "é", "😀"]);
      assert_eq!(split("é😀é😀", 2, Mode::Characters), ["é", "😀", "é", "😀"]);
   }

   #[test]
   fn every_piece_fits_and_nothing_is_lost() {
      let text = "  😀\tword\r\né e\u{301}\n".repeat(15_000);
      for mode in [Mode::Newlines, Mode::Spaces, Mode::Characters] {
         let chunks = split(&text, 2000, mode);
         assert!(chunks.iter().all(|chunk| !chunk.is_empty() && length(chunk) <= 2000));
         assert_eq!(chunks.concat(), text);
      }
   }

   #[test]
   fn json_and_rate_limits() {
      assert_eq!(message_body("a\"b\\\n"), r#"{"content":"a\"b\\\n"}"#);
      assert_eq!(retry_after(r#"{"message":"slow","retry_after": 4.25,"global":false}"#), Some(4.25));
      assert_eq!(retry_after("{}"), None);
   }
}
