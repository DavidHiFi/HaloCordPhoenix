//! The saved list of local channel names: one `channel id = name` per line.

use std::collections::BTreeMap;

/// Discord's own limit on a channel name.
pub const LONGEST: usize = 100;

/// A name ready to show: one line, trimmed, at most [`LONGEST`] characters. Empty means none.
#[must_use]
pub fn clean(name: &str) -> String {
   let one_line: String = name.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect();
   one_line.trim().chars().take(LONGEST).collect::<String>().trim_end().to_owned()
}

/// The names in `text`. Lines that are not `id = name` are skipped, and a later line wins.
#[must_use]
pub fn parse(text: &str) -> BTreeMap<u64, String> {
   let mut names = BTreeMap::new();
   for line in text.lines() {
      let Some((id, name)) = line.split_once('=') else {
         continue;
      };
      let Ok(id) = id.trim().parse::<u64>() else {
         continue;
      };
      let name = clean(name);
      if !name.is_empty() {
         names.insert(id, name);
      }
   }
   names
}

/// `names` as the saved text.
#[must_use]
pub fn render(names: &BTreeMap<u64, String>) -> String {
   names.iter().map(|(id, name)| format!("{id} = {name}")).collect::<Vec<_>>().join("\n")
}

/// What to change to go from `shown` to `wanted`: names to show, and channels to put back.
#[must_use]
pub fn diff(shown: &BTreeMap<u64, String>, wanted: &BTreeMap<u64, String>) -> (Vec<(u64, String)>, Vec<u64>) {
   let show = wanted.iter().filter(|(id, name)| shown.get(id) != Some(name)).map(|(id, name)| (*id, name.clone())).collect();
   let reset = shown.keys().filter(|id| !wanted.contains_key(id)).copied().collect();
   (show, reset)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn cleans_names() {
      assert_eq!(clean("  general\nchat  "), "general chat");
      assert_eq!(clean("   "), "");
      assert_eq!(clean(&"x".repeat(150)).len(), LONGEST);
   }

   #[test]
   fn parses_and_renders() {
      let names = parse("12 = memes\nnot a line\n34=a = b\n12 = memes two\n56 =   \nabc = no");
      assert_eq!(names.len(), 2);
      assert_eq!(names[&12], "memes two");
      assert_eq!(names[&34], "a = b");
      assert_eq!(render(&names), "12 = memes two\n34 = a = b");
      assert_eq!(parse(&render(&names)), names);
   }

   #[test]
   fn diffs() {
      let shown = parse("1 = a\n2 = b\n3 = c");
      let wanted = parse("1 = a\n2 = bee\n4 = d");
      let (show, reset) = diff(&shown, &wanted);
      assert_eq!(show, vec![(2, "bee".to_owned()), (4, "d".to_owned())]);
      assert_eq!(reset, vec![3]);
   }
}
