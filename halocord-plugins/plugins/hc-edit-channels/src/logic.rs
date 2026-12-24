//! The saved lists of local channel names (one `channel id = name` per line) and looks.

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

/// A channel's saved look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
   pub color:   Option<u32>,
   pub icon:    Option<String>,
   /// Take the category's colour when the channel has none of its own.
   pub inherit: bool,
}

/// What a channel's row draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
   pub color: Option<u32>,
   pub icon:  Option<String>,
}

#[must_use]
pub fn hex(color: u32) -> String {
   format!("#{color:06x}")
}

fn color(text: &str) -> Option<u32> {
   let digits = text.strip_prefix('#')?;
   (digits.len() == 6 && digits.chars().all(|digit| digit.is_ascii_hexdigit()))
      .then(|| u32::from_str_radix(digits, 16).ok())
      .flatten()
}

fn is_link(text: &str) -> bool {
   text.starts_with("https://") && text.len() > 8 && !text.contains(char::is_whitespace)
}

/// The look typed into the window, or what is wrong with it.
///
/// # Errors
///
/// When the colour is not `#rrggbb` or the picture is not an `https` link.
pub fn look(typed_color: &str, icon: &str, inherit: bool) -> Result<Look, &'static str> {
   let (typed_color, icon) = (typed_color.trim(), icon.trim());
   let color = if typed_color.is_empty() {
      None
   } else {
      Some(color(typed_color).ok_or("Write the colour as #rrggbb, like #89b4fa.")?)
   };
   if !icon.is_empty() && !is_link(icon) {
      return Err("The picture needs a link that starts with https://");
   }
   Ok(Look { color, icon: (!icon.is_empty()).then(|| icon.to_owned()), inherit })
}

/// The looks in `text`. Words that mean nothing are skipped, and a later line wins.
#[must_use]
pub fn parse_looks(text: &str) -> BTreeMap<u64, Look> {
   let mut looks = BTreeMap::new();
   for line in text.lines() {
      let Some((id, words)) = line.split_once('=') else {
         continue;
      };
      let Ok(id) = id.trim().parse::<u64>() else {
         continue;
      };
      let mut look = Look::default();
      for word in words.split_whitespace() {
         if word.eq_ignore_ascii_case("inherit") {
            look.inherit = true;
         } else if is_link(word) {
            look.icon = Some(word.to_owned());
         } else if let Some(color) = color(word) {
            look.color = Some(color);
         }
      }
      if look != Look::default() {
         looks.insert(id, look);
      }
   }
   looks
}

/// `looks` as the saved text.
#[must_use]
pub fn render_looks(looks: &BTreeMap<u64, Look>) -> String {
   let line = |(id, look): (&u64, &Look)| {
      let words = [look.color.map(hex), look.icon.clone(), look.inherit.then(|| "inherit".to_owned())];
      format!("{id} = {}", words.into_iter().flatten().collect::<Vec<_>>().join(" "))
   };
   looks.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What a row draws, given its category's own look.
#[must_use]
pub fn drawn(look: &Look, category: Option<&Look>) -> Drawn {
   let inherited = category.filter(|_| look.inherit).and_then(|category| category.color);
   Drawn { color: look.color.or(inherited), icon: look.icon.clone() }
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
   fn looks_round_trip() {
      let text = "1 = #89b4fa\n2 = https://x.example/a.png?b=c inherit\n3 = nonsense";
      let looks = parse_looks(text);
      assert_eq!(looks.len(), 2);
      assert_eq!(looks[&2].icon.as_deref(), Some("https://x.example/a.png?b=c"));
      assert_eq!(parse_looks(&render_looks(&looks)), looks);
      assert_eq!(drawn(&looks[&2], Some(&looks[&1])).color, Some(0x0089_b4fa));
      assert_eq!(drawn(&looks[&1], Some(&looks[&2])).color, Some(0x0089_b4fa));
   }

   #[test]
   fn checks_what_is_typed() {
      assert_eq!(look("", " ", false), Ok(Look::default()));
      assert!(look("blue", "", false).is_err() && look("#12345", "", false).is_err());
      assert!(look("", "http://x", false).is_err());
      assert_eq!(look("#FF0000", "", true).map(|look| look.color), Ok(Some(0x00ff_0000)));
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
