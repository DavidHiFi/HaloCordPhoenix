/// Strips the shared leading indent from text, after turning tabs into four
/// spaces. Lines that are blank do not count towards the shared indent.
#[must_use]
pub fn unindent(text: &str) -> String {
   let text = text.replace('\t', "    ");
   let shared = text
      .split('\n')
      .filter(|line| line.chars().any(|ch| !ch.is_whitespace()))
      .map(|line| line.len() - line.trim_start_matches(' ').len())
      .min()
      .unwrap_or(0);
   if shared == 0 {
      return text;
   }
   let cut = " ".repeat(shared);
   text
      .split('\n')
      .map(|line| line.strip_prefix(cut.as_str()).unwrap_or(line))
      .collect::<Vec<_>>()
      .join("\n")
}

/// Every fenced code block of two or more lines, with its body unindented.
/// Inline blocks on one line stay as they are.
#[must_use]
pub fn unindent_message(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(start) = rest.find("```") {
      let after = &rest[start + 3..];
      let Some(end) = after.find("```") else {
         break;
      };
      out.push_str(&rest[..start]);
      out.push_str(&block(&rest[start..start + 3 + end + 3]));
      rest = &after[end + 3..];
   }
   out.push_str(rest);
   out
}

fn block(whole: &str) -> String {
   let mut lines: Vec<&str> = whole.split('\n').collect();
   if lines.len() < 2 {
      return whole.to_owned();
   }
   let suffix = if lines.last() == Some(&"```") {
      lines.pop().unwrap_or_default()
   } else {
      ""
   };
   format!(
      "{}\n{}\n{suffix}",
      lines[0],
      unindent(&lines[1..].join("\n"))
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn strips_shared_indent() {
      assert_eq!(unindent("    a\n      b\n    c"), "a\n  b\nc");
   }

   #[test]
   fn tabs_count_as_four_spaces() {
      assert_eq!(unindent("\tx\n\t\ty"), "x\n    y");
   }

   #[test]
   fn blank_lines_do_not_count() {
      assert_eq!(unindent("  a\n\n  b"), "a\n\nb");
   }

   #[test]
   fn unindents_code_blocks_only() {
      let sent = "look:\n```rs\n    fn a() {\n        b();\n    }\n```\n  after";
      assert_eq!(
         unindent_message(sent),
         "look:\n```rs\nfn a() {\n    b();\n}\n```\n  after"
      );
   }

   #[test]
   fn inline_blocks_stay() {
      assert_eq!(unindent_message("use ```  x``` here"), "use ```  x``` here");
   }

   #[test]
   fn closing_fence_on_code_line_matches_original() {
      assert_eq!(unindent_message("```\n  a\n  b```"), "```\na\nb```\n");
   }

   #[test]
   fn unclosed_fence_is_left_alone() {
      assert_eq!(unindent_message("```\n  a"), "```\n  a");
   }
}
