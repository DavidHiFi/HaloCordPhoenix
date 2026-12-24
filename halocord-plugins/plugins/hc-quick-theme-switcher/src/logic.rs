//! The theme list, its order, and stepping through it.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
   /// A file in the themes folder.
   Local,
   /// A link to a CSS file on the web.
   Online,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
   pub name: String,
   /// The file name for a local theme, the link as written for an online one.
   pub id:   String,
   pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
   AToZ,
   ZToA,
   /// As the themes folder and the link list give them.
   AsListed,
}

/// The link without a leading `@light` or `@dark`.
pub fn clean_link(link: &str) -> &str {
   let trimmed = link.trim();
   for mode in ["@light", "@dark"] {
      if let Some(rest) = trimmed.strip_prefix(mode)
         && rest.starts_with(char::is_whitespace)
      {
         return rest.trim_start();
      }
   }
   trimmed
}

/// The last part of the link, without `.css`.
pub fn link_name(link: &str) -> String {
   let clean = clean_link(link);
   let last = clean
      .split(['?', '#'])
      .next()
      .unwrap_or(clean)
      .trim_end_matches('/')
      .rsplit('/')
      .next()
      .unwrap_or(clean);
   let name = last.strip_suffix(".css").unwrap_or(last);
   if name.is_empty() { clean.to_owned() } else { name.to_owned() }
}

/// One link per line; blank lines and `#` notes are skipped.
pub fn links(text: &str) -> Vec<String> {
   text
      .lines()
      .map(str::trim)
      .filter(|line| !line.is_empty() && !line.starts_with('#'))
      .map(str::to_owned)
      .collect()
}

pub fn online(text: &str) -> Vec<Item> {
   links(text)
      .into_iter()
      .map(|link| {
         Item {
            name: link_name(&link),
            id:   link,
            kind: Kind::Online,
         }
      })
      .collect()
}

pub fn sort(items: &mut [Item], order: Order) {
   let key = |item: &Item| item.name.to_lowercase();
   match order {
      Order::AToZ => items.sort_by_key(key),
      Order::ZToA => items.sort_by_key(|a| std::cmp::Reverse(key(a))),
      Order::AsListed => {},
   }
}

/// The index after a step forward or back, wrapping at both ends.
pub fn step(index: usize, len: usize, forward: bool) -> usize {
   if len == 0 {
      return 0;
   }
   let index = index.min(len - 1);
   if forward { (index + 1) % len } else { (index + len - 1) % len }
}

/// Where `old` sits in the new list, so a refresh keeps the place.
pub fn find(items: &[Item], kind: Kind, id: &str) -> Option<usize> {
   items.iter().position(|item| item.kind == kind && item.id == id)
}

/// "Added 2 themes", or None when the count did not change.
pub fn change_note(before: usize, after: usize, what: &str) -> Option<String> {
   if before == after {
      return None;
   }
   let (verb, count) = if after > before { ("Added", after - before) } else { ("Removed", before - after) };
   let plural = if count == 1 { "" } else { "s" };
   Some(format!("{verb} {count} {what}{plural}"))
}

/// Text as a JSON string.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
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

   fn item(name: &str) -> Item {
      Item {
         name: name.into(),
         id:   name.into(),
         kind: Kind::Local,
      }
   }

   #[test]
   fn names_links() {
      assert_eq!(link_name("https://x.dev/themes/Midnight.css"), "Midnight");
      assert_eq!(link_name("@dark https://x.dev/a/Nord.theme.css?v=2"), "Nord.theme");
      assert_eq!(link_name("@light   https://x.dev/b/"), "b");
      assert_eq!(clean_link("@darkish https://x"), "@darkish https://x");
   }

   #[test]
   fn reads_link_lists() {
      let items = online("https://a/One.css\n\n# off for now\n  https://b/Two.css  ");
      assert_eq!(items.len(), 2);
      assert_eq!(items[1].name, "Two");
      assert_eq!(items[1].kind, Kind::Online);
   }

   #[test]
   fn sorts_without_case() {
      let mut items = vec![item("beta"), item("Alpha"), item("gamma")];
      sort(&mut items, Order::AToZ);
      assert_eq!(items[0].name, "Alpha");
      sort(&mut items, Order::ZToA);
      assert_eq!(items[0].name, "gamma");
      let before = items.clone();
      sort(&mut items, Order::AsListed);
      assert_eq!(items, before);
   }

   #[test]
   fn steps_and_wraps() {
      assert_eq!(step(0, 3, true), 1);
      assert_eq!(step(2, 3, true), 0);
      assert_eq!(step(0, 3, false), 2);
      assert_eq!(step(9, 3, true), 0);
      assert_eq!(step(0, 0, true), 0);
   }

   #[test]
   fn finds_and_notes() {
      let items = vec![item("a"), item("b")];
      assert_eq!(find(&items, Kind::Local, "b"), Some(1));
      assert_eq!(find(&items, Kind::Online, "b"), None);
      assert_eq!(change_note(2, 3, "theme"), Some("Added 1 theme".into()));
      assert_eq!(change_note(5, 2, "local theme"), Some("Removed 3 local themes".into()));
      assert_eq!(change_note(2, 2, "theme"), None);
   }

   #[test]
   fn quotes() {
      assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
      assert_eq!(quote("x\ny"), r#""x\u000ay""#);
   }
}
