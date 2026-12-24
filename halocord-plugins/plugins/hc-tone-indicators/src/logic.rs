//! Finds tone indicators like `/j` or `/srs` in a message and says what each one means.

/// The built-in tags. A leading `_` marks an alias of another tag.
pub const DEFAULTS: &[(&str, &str)] = &[
   ("j", "Joking"),
   ("hj", "Half Joking"),
   ("s", "Sarcastic"),
   ("_sarc", "Sarcastic"),
   ("gen", "Genuine"),
   ("_g", "Genuine"),
   ("genq", "Genuine Question"),
   ("_gq", "Genuine Question"),
   ("srs", "Serious"),
   ("nsrs", "Non-Serious"),
   ("pos", "Positive Connotation"),
   ("_pc", "Positive Connotation"),
   ("neu", "Neutral Connotation"),
   ("neg", "Negative Connotation"),
   ("_nc", "Negative Connotation"),
   ("p", "Platonic"),
   ("r", "Romantic"),
   ("a", "Alterous"),
   ("c", "Copypasta"),
   ("l", "Lyrics"),
   ("_ly", "Lyrics"),
   ("lh", "Light-Hearted"),
   ("nm", "Not Mad"),
   ("lu", "A Little Upset"),
   ("nbh", "Not Directed At Anybody Here"),
   ("nay", "Not Directed At You"),
   ("ay", "Directed At You"),
   ("nsb", "Not Subtweeting"),
   ("x", "Sexual Intent"),
   ("_sx", "Sexual Intent"),
   ("nx", "Non-Sexual Intent"),
   ("_nsx", "Non-Sexual Intent"),
   ("rh", "Rhetorical Question"),
   ("_rt", "Rhetorical Question"),
   ("t", "Teasing"),
   ("ij", "Inside Joke"),
   ("m", "Metaphorically"),
   ("li", "Literally"),
   ("hyp", "Hyperbole"),
   ("ex", "Exaggeration"),
   ("f", "Fake"),
   ("q", "Quote"),
   ("th", "Threat"),
   ("cb", "Clickbait"),
   ("ref", "Reference"),
   ("nf", "Not Forced"),
   ("nbr", "Not Being Rude"),
   ("ot", "Off-Topic"),
   ("nj", "Not Joking"),
   ("naj", "Not A Joke"),
];

/// Reads `jk=Joking; srs=Serious` into lower-case pairs. Entries without `=` are skipped.
pub fn custom(raw: &str) -> Vec<(String, String)> {
   raw.split(';')
      .filter_map(|entry| {
         let (key, meaning) = entry.split_once('=')?;
         let key = key.trim().to_lowercase();
         let meaning = meaning.trim();
         (!key.is_empty() && !meaning.is_empty()).then(|| (key, meaning.to_owned()))
      })
      .collect()
}

fn lookup<'a>(tag: &str, custom: &'a [(String, String)]) -> Option<&'a str> {
   let alias = format!("_{tag}");
   let in_custom = |key: &str| {
      custom
         .iter()
         .find(|(name, _)| name == key)
         .map(|(_, meaning)| meaning.as_str())
   };
   in_custom(tag)
      .or_else(|| in_custom(&alias))
      .or_else(|| DEFAULTS.iter().find(|(name, _)| *name == tag).map(|(_, m)| *m))
      .or_else(|| DEFAULTS.iter().find(|(name, _)| *name == alias).map(|(_, m)| *m))
}

fn is_word(c: char) -> bool {
   c.is_alphanumeric() || c == '_'
}

/// Drops text between backticks, so code is never read as tags.
fn without_code(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(start) = rest.find('`') {
      out.push_str(&rest[..start]);
      let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
      let fence = &rest[start..start + ticks];
      let after = &rest[start + ticks..];
      match after.find(fence) {
         Some(end) => {
            out.push(' ');
            rest = &after[end + ticks..];
         },
         None => {
            out.push_str(&rest[start..]);
            rest = "";
         },
      }
   }
   out.push_str(rest);
   out
}

/// Every tag in `text`, in order and once each, with what it means.
pub fn find(
   text: &str,
   prefix: &str,
   custom: &[(String, String)],
   skip_code: bool,
) -> Vec<(String, String)> {
   let prefix = if prefix.is_empty() { "/" } else { prefix };
   let markdown = prefix.chars().any(|c| "*_~`|".contains(c));
   let text = if skip_code { without_code(text) } else { text.to_owned() };
   let mut found: Vec<(String, String)> = Vec::new();
   let mut index = 0;
   while let Some(offset) = text[index..].find(prefix) {
      let at = index + offset;
      index = at + prefix.len();
      let mut start = at;
      if markdown && text[..start].ends_with('\\') {
         start -= 1;
      }
      // A backtick only survives here when code is read too, so `/j` still counts.
      let before_ok = text[..start].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '`');
      if !before_ok {
         continue;
      }
      let word: String = text[index..].chars().take_while(|c| is_word(*c)).collect();
      if word.is_empty() {
         continue;
      }
      let next = text[index + word.len()..].chars().next();
      if next == Some('/') {
         continue;
      }
      let tag = word.to_lowercase();
      if let Some(meaning) = lookup(&tag, custom)
         && !found.iter().any(|(seen, _)| *seen == tag)
      {
         found.push((tag, meaning.to_owned()));
      }
   }
   found
}

/// One line for under the message, like `/j Joking · /srs Serious`.
pub fn line(found: &[(String, String)], prefix: &str, label: &str) -> Option<String> {
   if found.is_empty() {
      return None;
   }
   let prefix = if prefix.is_empty() { "/" } else { prefix };
   let body = found
      .iter()
      .map(|(tag, meaning)| format!("{prefix}{tag} {meaning}"))
      .collect::<Vec<_>>()
      .join(" · ");
   let label = label.trim();
   Some(if label.is_empty() { body } else { format!("{label} {body}") })
}

#[cfg(test)]
mod tests {
   use super::*;

   fn tags(text: &str) -> Vec<String> {
      find(text, "/", &[], true).into_iter().map(|(tag, _)| tag).collect()
   }

   #[test]
   fn finds_tags_after_space_or_start() {
      assert_eq!(tags("/j that was funny"), ["j"]);
      assert_eq!(tags("lol ok /srs"), ["srs"]);
      assert_eq!(tags("ok /J!"), ["j"]);
   }

   #[test]
   fn ignores_paths_and_sed_and_unknowns() {
      assert!(tags("see a/j").is_empty());
      assert!(tags("s/j/k").is_empty());
      assert!(tags("/notatag here").is_empty());
      assert!(tags("/j/").is_empty());
   }

   #[test]
   fn aliases_and_custom_win() {
      assert_eq!(find("/sarc", "/", &[], true)[0].1, "Sarcastic");
      let own = custom("jk=Just Kidding; srs = Very Serious;bad");
      assert_eq!(own.len(), 2);
      assert_eq!(find("/jk /srs", "/", &own, true), [
         ("jk".to_owned(), "Just Kidding".to_owned()),
         ("srs".to_owned(), "Very Serious".to_owned())
      ]);
   }

   #[test]
   fn each_tag_once_and_code_skipped() {
      assert_eq!(tags("/j /j /hj"), ["j", "hj"]);
      assert!(tags("`/j`").is_empty());
      assert_eq!(find("`/j`", "/", &[], false).len(), 1);
   }

   #[test]
   fn other_prefixes() {
      assert_eq!(find("ok ~j", "~", &[], true).len(), 1);
      assert_eq!(find("ok \\*j", "*", &[], true).len(), 1);
   }

   #[test]
   fn builds_line() {
      let found = find("/j /srs", "/", &[], true);
      assert_eq!(line(&found, "/", "").unwrap(), "/j Joking · /srs Serious");
      assert_eq!(line(&found, "/", "Tone:").unwrap(), "Tone: /j Joking · /srs Serious");
      assert!(line(&[], "/", "").is_none());
   }
}
