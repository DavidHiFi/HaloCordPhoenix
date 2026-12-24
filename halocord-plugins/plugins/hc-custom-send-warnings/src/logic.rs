//! Warning rules, one per line: `match => warning`. A match written as `/pattern/flags` is a
//! regular expression; anything else is plain text found anywhere, case ignored. Lines starting
//! with `#` are notes.

/// The warning shown when a rule gives none.
pub const ASK: &str = "Are you sure you want to send this?";

#[derive(Debug, PartialEq, Eq)]
pub enum Match {
   /// Plain text, lower case.
   Text(String),
   /// A regular expression's source and flags.
   Pattern { source: String, flags: String },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
   pub found:   Match,
   pub warning: String,
}

fn pattern(text: &str) -> Option<Match> {
   let inner = text.strip_prefix('/')?;
   let (source, flags) = inner.rsplit_once('/')?;
   if source.is_empty() || !flags.chars().all(|flag| "gimsuy".contains(flag)) {
      return None;
   }
   Some(Match::Pattern { source: source.to_owned(), flags: flags.to_owned() })
}

#[must_use]
pub fn parse(text: &str) -> Vec<Rule> {
   text.lines()
      .map(str::trim)
      .filter(|line| !line.is_empty() && !line.starts_with('#'))
      .map(|line| {
         let (found, warning) = line.split_once("=>").map_or((line, ""), |(found, warning)| (found.trim(), warning.trim()));
         let found = pattern(found).unwrap_or_else(|| Match::Text(found.to_lowercase()));
         Rule { found, warning: if warning.is_empty() { ASK.to_owned() } else { warning.to_owned() } }
      })
      .filter(|rule| !matches!(&rule.found, Match::Text(text) if text.is_empty()))
      .collect()
}

/// Whether plain-text rule `needle` (lower case) is in `text`.
#[must_use]
pub fn contains(text: &str, needle: &str) -> bool {
   text.to_lowercase().contains(needle)
}

/// The first `limit` characters of `text`, with an ellipsis when cut.
#[must_use]
pub fn preview(text: &str, limit: usize) -> String {
   let mut cut: String = text.chars().take(limit).collect();
   if text.chars().nth(limit).is_some() {
      cut.push('…');
   }
   cut
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn rules() {
      let rules = parse("# notes\npassword => That looks like a password\n/\\bkys\\b/i\n\n  => nothing\n/broken/zz => odd");
      assert_eq!(rules.len(), 3);
      assert_eq!(rules[0], Rule { found: Match::Text("password".to_owned()), warning: "That looks like a password".to_owned() });
      assert_eq!(rules[1], Rule { found: Match::Pattern { source: "\\bkys\\b".to_owned(), flags: "i".to_owned() }, warning: ASK.to_owned() });
      assert_eq!(rules[2].found, Match::Text("/broken/zz".to_owned()));
   }

   #[test]
   fn matching_and_preview() {
      assert!(contains("My PassWord is", "password"));
      assert!(!contains("pass word", "password"));
      assert_eq!(preview("abcdef", 3), "abc…");
      assert_eq!(preview("abc", 3), "abc");
   }
}
