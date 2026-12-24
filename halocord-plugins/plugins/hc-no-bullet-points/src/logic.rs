//! Which lines Discord would turn into a list and how to escape them, with no
//! Sunbird calls, so it tests on the host.

/// Which list markers to escape.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
   pub dash: bool,
   pub star: bool,
   pub plus: bool,
   /// `1. ` style numbered lines.
   pub numbered: bool,
   /// Leave lines inside a ``` block as typed.
   pub skip_code: bool,
}

impl Default for Rules {
   fn default() -> Self {
      Self {
         dash: true,
         star: true,
         plus: true,
         numbered: false,
         skip_code: true,
      }
   }
}

/// `text` with each list marker escaped, or `None` when no line is a list
/// item.
#[must_use]
pub fn rewrite(text: &str, rules: &Rules) -> Option<String> {
   let mut fenced = false;
   let mut changed = false;
   let lines: Vec<String> = text
      .split('\n')
      .map(|line| {
         if let Some(after_fence) = line.trim_start().strip_prefix("```") {
            fenced = !fenced && !after_fence.contains("```");
            return line.to_owned();
         }
         if fenced && rules.skip_code {
            return line.to_owned();
         }
         let Some(escaped) = escape(line, rules) else {
            return line.to_owned();
         };
         changed = true;
         escaped
      })
      .collect();
   changed.then(|| lines.join("\n"))
}

/// `line` with its list marker escaped, when Discord would make it a list
/// item.
fn escape(line: &str, rules: &Rules) -> Option<String> {
   let body = line.trim_start_matches(marker_space);
   let indent = &line[..line.len() - body.len()];
   for (marker, enabled) in [('-', rules.dash), ('*', rules.star), ('+', rules.plus)] {
      if let Some(rest) = body.strip_prefix(marker).filter(|_| enabled) {
         let content = rest.trim_start_matches(marker_space);
         if content.len() != rest.len() {
            return Some(format!("{indent}\\{marker} {content}"));
         }
      }
   }
   if rules.numbered {
      let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
      if digits > 0 && body[digits..].starts_with(". ") {
         return Some(format!("{indent}{}\\{}", &body[..digits], &body[digits..]));
      }
   }
   None
}

// EquiTweaks uses JavaScript whitespace. Keep the source line ending intact.
fn marker_space(c: char) -> bool {
   matches!(
      c,
      ' ' | '\t' | '\u{000B}' | '\u{000C}' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
         ..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn on(text: &str) -> String {
      rewrite(text, &Rules::default()).unwrap_or_else(|| text.to_owned())
   }

   #[test]
   fn escapes_each_marker_but_not_in_code() {
      assert_eq!(
         on("- one\n* two\n  + three"),
         "\\- one\n\\* two\n  \\+ three"
      );
      assert_eq!(on("a - b\n-no"), "a - b\n-no");
      assert_eq!(on("```\n- keep\n```\n- go"), "```\n- keep\n```\n\\- go");
   }

   #[test]
   fn same_line_fence_does_not_protect_later_lines() {
      assert_eq!(on("```sample```\n- item"), "```sample```\n\\- item");
   }

   #[test]
   fn normalizes_marker_spacing_and_preserves_crlf() {
      assert_eq!(
         on("  -\t one\r\n*   two\r\n+\u{00a0}three"),
         "  \\- one\r\n\\* two\r\n\\+ three"
      );
      assert_eq!(on("-\r\nplain"), "-\r\nplain");
      assert_eq!(on("\\-   already escaped"), "\\-   already escaped");
   }

   #[test]
   fn plain_text_gives_none() {
      assert_eq!(rewrite("hello\nthere", &Rules::default()), None);
      assert_eq!(rewrite("1. first", &Rules::default()), None);
   }

   #[test]
   fn each_marker_and_numbers_follow_their_setting() {
      let rules = Rules {
         star: false,
         numbered: true,
         ..Rules::default()
      };
      assert_eq!(rewrite("* keep", &rules), None);
      assert_eq!(rewrite("12. first", &rules).as_deref(), Some("12\\. first"));
      assert_eq!(rewrite("12.nope", &rules), None);
      let rules = Rules {
         skip_code: false,
         ..Rules::default()
      };
      assert_eq!(
         rewrite("```\n- in\n```", &rules).as_deref(),
         Some("```\n\\- in\n```")
      );
   }
}
