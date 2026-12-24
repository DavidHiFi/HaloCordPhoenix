//! Custom commands ("tags"): reading them from the settings box and filling in their blanks.

/// Discord lists at most 100 commands for one app, so no more are made.
pub const MOST_TAGS: usize = 100;
/// Discord allows 25 options on a command, one of them is `ephemeral`.
pub const MOST_ARGUMENTS: usize = 24;
/// How much of each message `/tags` shows, as the original does.
pub const PREVIEW: usize = 72;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
   pub name:    String,
   pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blank {
   pub name:    String,
   /// Filled in when the person leaves it out; without one the blank must be given.
   pub default: Option<String>,
}

/// A name Discord takes for a command or option: lower case letters, digits, `-` and `_`, up to 32.
pub fn clean_name(typed: &str) -> String {
   typed
      .trim()
      .trim_start_matches('/')
      .to_lowercase()
      .chars()
      .map(|c| if c.is_whitespace() { '-' } else { c })
      .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
      .take(32)
      .collect()
}

/// One tag per line as `name: message`. Blank lines and lines starting with `#` are skipped, a
/// later line with the same name wins, and `\n` in a message becomes a line break when sent.
pub fn parse_tags(text: &str) -> Vec<Tag> {
   let mut tags: Vec<Tag> = Vec::new();
   for line in text.lines().map(str::trim) {
      if line.is_empty() || line.starts_with('#') {
         continue;
      }
      let Some((name, message)) = line.split_once(':') else {
         continue;
      };
      let name = clean_name(name);
      let message = message.trim();
      if name.is_empty() || message.is_empty() {
         continue;
      }
      if let Some(kept) = tags.iter_mut().find(|tag| tag.name == name) {
         kept.message = message.to_owned();
      } else if tags.len() < MOST_TAGS {
         tags.push(Tag { name, message: message.to_owned() });
      }
   }
   tags
}

/// Each `{{name}}` or `{{name=default}}` in a message, in order, without repeats.
fn holes(message: &str) -> Vec<(usize, usize, &str)> {
   let mut found = Vec::new();
   let mut from = 0;
   while let Some(open) = message[from..].find("{{").map(|at| from + at) {
      let Some(close) = message[open + 2..].find("}}").map(|at| open + 2 + at) else {
         break;
      };
      found.push((open, close + 2, &message[open + 2..close]));
      from = close + 2;
   }
   found
}

/// The blanks a tag's message asks for, as the original reads them.
pub fn blanks(message: &str) -> Vec<Blank> {
   let mut list: Vec<Blank> = Vec::new();
   for (.., inside) in holes(message) {
      let mut parts = inside.splitn(2, '=').map(str::trim);
      let name = clean_name(parts.next().unwrap_or_default());
      if name.is_empty() || name == "ephemeral" || list.iter().any(|blank| blank.name == name) {
         continue;
      }
      if list.len() == MOST_ARGUMENTS {
         break;
      }
      list.push(Blank { name, default: parts.next().map(str::to_owned) });
   }
   list
}

/// The message with each blank filled from `given`, else its default, else left as typed.
pub fn fill(message: &str, given: &dyn Fn(&str) -> Option<String>) -> String {
   let mut out = String::with_capacity(message.len());
   let mut last = 0;
   for (start, end, inside) in holes(message) {
      out.push_str(&message[last..start]);
      let mut parts = inside.splitn(2, '=').map(str::trim);
      let name = clean_name(parts.next().unwrap_or_default());
      let default = parts.next();
      match given(&name).or_else(|| default.map(str::to_owned)) {
         Some(value) => out.push_str(&value),
         None => out.push_str(&message[start..end]),
      }
      last = end;
   }
   out.push_str(&message[last..]);
   out.replace("\\n", "\n")
}

/// What `/tags` shows: each tag with the start of its message.
pub fn listing(tags: &[Tag]) -> String {
   if tags.is_empty() {
      return "Woops! There are no tags yet, add one on this plugin's settings page!".to_owned();
   }
   tags
      .iter()
      .map(|tag| {
         let flat = tag.message.replace("\\n", " ");
         let cut: String = flat.chars().take(PREVIEW).collect();
         let more = if flat.chars().count() > PREVIEW { "..." } else { "" };
         format!("`{}`: {cut}{more}", tag.name)
      })
      .collect::<Vec<_>>()
      .join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_tags() {
      let tags = parse_tags("# notes\nhi: Hello {{name}}!\n\nbad line\nHi There: two\nhi: Hey {{name=you}}\n: none");
      assert_eq!(tags.len(), 2);
      assert_eq!(tags[0], Tag { name: "hi".to_owned(), message: "Hey {{name=you}}".to_owned() });
      assert_eq!(tags[1].name, "hi-there");
      let many: String = (0..150).map(|n| format!("t{n}: x\n")).collect();
      assert_eq!(parse_tags(&many).len(), MOST_TAGS);
   }

   #[test]
   fn finds_blanks() {
      let found = blanks("{{Who}} {{who}} {{when = now}} {{}} {{ephemeral}} {{open");
      assert_eq!(found, vec![
         Blank { name: "who".to_owned(), default: None },
         Blank { name: "when".to_owned(), default: Some("now".to_owned()) },
      ]);
   }

   #[test]
   fn fills_blanks() {
      let given = |name: &str| (name == "who").then(|| "Sam".to_owned());
      assert_eq!(fill("Hi {{who}}, {{when=now}}\\nbye {{gone}}", &given), "Hi Sam, now\nbye {{gone}}");
      assert_eq!(listing(&[]), "Woops! There are no tags yet, add one on this plugin's settings page!");
      let long = Tag { name: "a".to_owned(), message: "x".repeat(80) };
      assert_eq!(listing(&[long]), format!("`a`: {}...", "x".repeat(PREVIEW)));
   }
}
