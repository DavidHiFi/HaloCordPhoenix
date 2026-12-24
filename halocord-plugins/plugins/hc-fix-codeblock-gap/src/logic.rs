//! Where a code block's trailing line break is, with no Sunbird calls, so it tests on the host.

const FENCE: &str = "```";

/// `text` without the one line break straight after each closed code block, or `None` when there
/// is nothing to take out.
#[must_use]
pub fn close_gaps(text: &str) -> Option<String> {
   let mut out = String::new();
   let mut rest = text;
   let mut changed = false;
   while let Some((open, _)) = rest.match_indices(FENCE).find(|(index, _)| {
      let slashes = rest.as_bytes()[..*index]
         .iter()
         .rev()
         .take_while(|&&b| b == b'\\')
         .count();
      slashes % 2 == 0
   }) {
      let body = &rest[open + FENCE.len()..];
      let Some(end) = closing(body) else {
         break;
      };
      let after = open + FENCE.len() + end;
      out.push_str(&rest[..after]);
      rest = &rest[after..];
      if let Some(below) = rest
         .strip_prefix("\r\n")
         .or_else(|| rest.strip_prefix('\n'))
         .filter(|below| plain(below))
      {
         rest = below;
         changed = true;
      }
   }
   out.push_str(rest);
   changed.then_some(out)
}

/// Whether the line at the start of `below` still draws the same without a line break before it.
/// Headings, quotes, lists and code blocks only count at the start of a line.
fn plain(below: &str) -> bool {
   let line = below.lines().next().unwrap_or_default();
   let body = line.trim_start();
   let digits = body.bytes().take_while(u8::is_ascii_digit).count();
   let numbered = digits > 0
      && body[digits..]
         .strip_prefix('.')
         .is_some_and(starts_with_space);
   let marked = ["#", ">", FENCE].iter().any(|mark| body.starts_with(mark))
      || ["-", "*", "+", "-#"]
         .iter()
         .any(|mark| body.strip_prefix(mark).is_some_and(starts_with_space));
   !below.is_empty() && !numbered && !marked
}

fn starts_with_space(text: &str) -> bool {
   text.chars().next().is_some_and(char::is_whitespace)
}

/// The byte after the fence that closes a block holding `body`, which can't be empty.
fn closing(body: &str) -> Option<usize> {
   let content = body.trim_start_matches('\n');
   let first = content.chars().next()?.len_utf8();
   Some(body.len() - content.len() + first + content[first..].find(FENCE)? + FENCE.len())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn one_break_after_a_block_goes() {
      assert_eq!(
         close_gaps("```rs\na\n```\nhi").as_deref(),
         Some("```rs\na\n```hi")
      );
      assert_eq!(
         close_gaps("x\n```a```\n\nhi").as_deref(),
         Some("x\n```a```\nhi")
      );
   }

   #[test]
   fn every_block_counts() {
      assert_eq!(
         close_gaps("```a```\nb\n```c```\nd").as_deref(),
         Some("```a```b\n```c```d")
      );
      assert_eq!(
         close_gaps("```a```\n```c```\nd").as_deref(),
         Some("```a```\n```c```d")
      );
   }

   #[test]
   fn lines_that_need_their_break_keep_it() {
      for below in [
         "# big", "> quote", "- item", "* item", "12. item", "-# small", "```c```",
      ] {
         assert_eq!(close_gaps(&format!("```a```\n{below}")), None, "{below}");
      }
      assert_eq!(
         close_gaps("```a```\n**b**").as_deref(),
         Some("```a```**b**")
      );
   }

   #[test]
   fn handles_crlf_and_preserves_tab_separated_markup() {
      assert_eq!(
         close_gaps("```x```\r\nplain").as_deref(),
         Some("```x```plain")
      );
      for text in [
         "```x```\r\n+\titem",
         "```x```\n1.\titem",
         "```x```\n-#\ttext",
      ] {
         assert_eq!(close_gaps(text), None, "{text:?}");
      }
   }

   #[test]
   fn ignores_escaped_openers_and_empty_fences() {
      assert_eq!(close_gaps("\\```literal```\nafter"), None);
      assert_eq!(close_gaps("```\n```\nafter"), None);
   }

   #[test]
   fn the_rest_stays() {
      for text in [
         "",
         "hi\nthere",
         "```a```",
         "```a```\n",
         "```open\nhi",
         "``` ```hi",
         "``````\n",
      ] {
         assert_eq!(close_gaps(text), None, "{text:?}");
      }
   }
}
