//! Reads `s/find/replace/flags` and works out the edited text.

/// The characters that may split a command, as in `s/a/b/` or `s|a|b|`.
const SEPARATORS: &str = "/|$#@!";
/// Flags after the last separator. `r` flips regex mode, the rest are JavaScript's.
const FLAGS: &str = "rgmisudyv";

#[derive(Debug, PartialEq, Eq)]
pub struct Sed {
   pub separator: char,
   pub find:      String,
   pub replace:   String,
   pub flags:     String,
}

impl Sed {
   /// Regex mode unless `r` is given, or the other way round when `regex_by_default` is on.
   pub fn regex(&self, regex_by_default: bool) -> bool {
      self.flags.contains('r') != regex_by_default
   }
}

/// One part of the command: text up to a separator that has no backslash right before it.
fn part(chars: &[char], start: usize, separator: char) -> (String, usize) {
   let mut end = start;
   while end < chars.len() {
      if chars[end] == separator && (end == start || chars[end - 1] != '\\') {
         break;
      }
      end += 1;
   }
   (chars[start..end].iter().collect(), end)
}

/// Reads a command, or None when `text` is an ordinary message.
pub fn parse(text: &str) -> Option<Sed> {
   if text.contains('\n') {
      return None;
   }
   let chars: Vec<char> = text.chars().collect();
   if chars.first() != Some(&'s') {
      return None;
   }
   let separator = *chars.get(1)?;
   if !SEPARATORS.contains(separator) {
      return None;
   }
   let (find, at) = part(&chars, 2, separator);
   if at >= chars.len() {
      return None;
   }
   let (replace, at) = part(&chars, at + 1, separator);
   let flags: String = if at < chars.len() {
      chars[at + 1..].iter().collect()
   } else {
      String::new()
   };
   if !flags.chars().all(|flag| FLAGS.contains(flag)) {
      return None;
   }
   Some(Sed { separator, find, replace, flags })
}

/// Plain mode lets `\*`, `\?`, `\+` and `\/` stand for the bare character.
fn unescape_plain(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut chars = text.chars().peekable();
   while let Some(ch) = chars.next() {
      if ch == '\\'
         && let Some(&next) = chars.peek()
         && "*?+/".contains(next)
      {
         out.push(next);
         chars.next();
         continue;
      }
      out.push(ch);
   }
   out
}

/// Plain text as a JavaScript pattern that matches it exactly.
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      if "\\^$.*+?()[]{}|/".contains(ch) {
         out.push('\\');
      }
      out.push(ch);
   }
   out
}

/// JavaScript flags the host regex takes.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct Flags {
   pub global:      bool,
   pub ignore_case: bool,
   pub multiline:   bool,
   pub dot_all:     bool,
   pub unicode:     bool,
}

/// What to hand the host: `source` as `new RegExp(source, flags)`, then `text.replace` with
/// `replacement`. JavaScript's own replace rules apply, so `$&`, `$1` and `$<name>` work.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
   pub source:      String,
   pub flags:       Flags,
   pub replacement: String,
}

pub fn plan(sed: &Sed, regex_by_default: bool) -> Plan {
   let has = |flag| sed.flags.contains(flag);
   let flags = Flags {
      global:      has('g'),
      ignore_case: has('i'),
      multiline:   has('m'),
      dot_all:     has('s'),
      // `v` is the newer unicode mode; plain unicode is the nearest the host has.
      unicode:     has('u') || has('v'),
   };
   if sed.regex(regex_by_default) {
      // Sticky starts at the first letter; a lookbehind for any letter fails only there.
      let source = if has('y') {
         format!(r"(?<![\s\S])(?:{})", sed.find)
      } else {
         sed.find.clone()
      };
      Plan { source, flags, replacement: sed.replace.clone() }
   } else {
      Plan {
         source: escape(&unescape_plain(&sed.find)),
         flags,
         replacement: unescape_plain(&sed.replace),
      }
   }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
   Nothing,
   Edit(String),
   /// The text is gone and there is no file to keep the message alive.
   Delete,
}

pub fn change(old: &str, new: String, has_files: bool) -> Change {
   if new.trim().is_empty() && !has_files {
      Change::Delete
   } else if new == old {
      Change::Nothing
   } else {
      Change::Edit(new)
   }
}

pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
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
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn planned(command: &str) -> Plan {
      plan(&parse(command).unwrap(), false)
   }

   #[test]
   fn reads_commands() {
      assert_eq!(parse("s/cat/dog/g"), Some(Sed {
         separator: '/',
         find:      "cat".into(),
         replace:   "dog".into(),
         flags:     "g".into(),
      }));
      assert_eq!(parse("s|a|b").unwrap().replace, "b");
      assert_eq!(parse("s/a/").unwrap().replace, "");
      assert_eq!(parse("s//x/").unwrap().find, "");
      assert_eq!(parse(r"s/a\/b/c/").unwrap().find, r"a\/b");
   }

   #[test]
   fn ignores_ordinary_text() {
      assert_eq!(parse("sure thing"), None);
      assert_eq!(parse("s/a"), None);
      assert_eq!(parse("s/a/b/zz"), None);
      assert_eq!(parse("s/a/b/\nmore"), None);
      assert_eq!(parse("hello"), None);
   }

   #[test]
   fn plain_text_is_escaped() {
      let plan = planned("s/a.b/x/g");
      assert_eq!(plan.source, r"a\.b");
      assert!(plan.flags.global);
      assert_eq!(planned(r"s/a\*/x/").source, r"a\*");
      assert_eq!(planned(r"s/x/a\+b/").replacement, "a+b");
      assert_eq!(planned("s/(c)/$&/").source, r"\(c\)");
      assert_eq!(planned("s/a/$$5/").replacement, "$$5");
   }

   #[test]
   fn regex_is_passed_through() {
      let plan = planned(r"s/(\w+) (\w+)/$2 $1/rgi");
      assert_eq!(plan.source, r"(\w+) (\w+)");
      assert_eq!(plan.replacement, "$2 $1");
      assert_eq!(plan.flags, Flags { global: true, ignore_case: true, ..Flags::default() });
      assert_eq!(planned("s/b/x/ry").source, r"(?<![\s\S])(?:b)");
      assert!(planned("s/b/x/rv").flags.unicode);
      assert!(planned("s/a/b/rms").flags.dot_all);
   }

   #[test]
   fn regex_by_default_flips_r() {
      assert_eq!(plan(&parse("s/c.t/dog/").unwrap(), true).source, "c.t");
      assert_eq!(plan(&parse("s/c.t/dog/r").unwrap(), true).source, r"c\.t");
   }

   #[test]
   fn decides_the_change() {
      assert_eq!(change("a", "a".into(), false), Change::Nothing);
      assert_eq!(change("a", "b".into(), false), Change::Edit("b".into()));
      assert_eq!(change("a", " ".into(), false), Change::Delete);
      assert_eq!(change("a", "".into(), true), Change::Edit(String::new()));
   }
}
