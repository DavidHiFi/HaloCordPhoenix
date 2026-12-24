//! 7TV emote sets turned into names and links. Kept free of the SDK so it tests on the host.

/// The host takes at most this many `:` rows from one plugin.
pub const MAX_ROWS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emote {
   pub name:     String,
   /// Like `https://cdn.7tv.app/emote/<id>`.
   pub host:     String,
   pub animated: bool,
   /// File names 7TV has for it, like `3x.webp`.
   pub files:    Vec<String>,
}

/// The emote set ids in `text`, which may be ids or 7TV links, split by commas or spaces.
pub fn set_ids(text: &str) -> Vec<String> {
   let mut ids = Vec::new();
   for piece in text.split(|letter: char| letter == ',' || letter.is_whitespace()) {
      let id = piece.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
      let id = id.split(['?', '#']).next().unwrap_or_default();
      if !id.is_empty() && id.chars().all(|letter| letter.is_ascii_alphanumeric()) {
         let id = id.to_owned();
         if !ids.contains(&id) {
            ids.push(id);
         }
      }
   }
   ids
}

/// The link sent for `emote` at `scale` (1 to 4), in `still` or `moving` format when 7TV has it,
/// else in WebP, which every emote has.
pub fn link(emote: &Emote, scale: u8, still: &str, moving: &str) -> String {
   let scale = scale.clamp(1, 4);
   let wanted = format!("{scale}x.{}", if emote.animated { moving } else { still });
   let file = if emote.files.contains(&wanted) { wanted } else { format!("{scale}x.webp") };
   let host = emote.host.trim_end_matches('/');
   let host = if host.starts_with("//") { format!("https:{host}") } else { host.to_owned() };
   format!("{host}/{file}")
}

/// Every set's emotes as one list, the first set's name winning a clash, cut to `MAX_ROWS`.
pub fn merge(sets: Vec<Vec<Emote>>) -> Vec<Emote> {
   let mut all: Vec<Emote> = Vec::new();
   for emote in sets.into_iter().flatten() {
      if all.len() == MAX_ROWS {
         break;
      }
      let fits = !emote.name.is_empty() && emote.name.len() <= 256 && emote.host.len() < 1900;
      if fits && !all.iter().any(|kept| kept.name == emote.name) {
         all.push(emote);
      }
   }
   all
}

/// Up to `most` emotes matching `typed`: exact names first, then names starting with it, then
/// names holding it, ignoring case.
pub fn search<'a>(emotes: &'a [Emote], typed: &str, most: usize) -> Vec<&'a Emote> {
   let typed = typed.trim().trim_matches(':').to_lowercase();
   let mut found: Vec<(u8, &Emote)> = emotes
      .iter()
      .filter_map(|emote| {
         let name = emote.name.to_lowercase();
         let rank = if name == typed {
            0
         } else if name.starts_with(&typed) {
            1
         } else if name.contains(&typed) {
            2
         } else {
            return None;
         };
         Some((rank, emote))
      })
      .collect();
   found.sort_by_key(|(rank, emote)| (*rank, emote.name.len()));
   found.into_iter().take(most).map(|(_, emote)| emote).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn emote(name: &str, animated: bool) -> Emote {
      let kind = if animated { "gif" } else { "png" };
      Emote {
         name: name.to_owned(),
         host: "//cdn.7tv.app/emote/AAA".to_owned(),
         animated,
         files: vec!["3x.webp".to_owned(), format!("3x.{kind}")],
      }
   }

   #[test]
   fn reads_set_ids() {
      assert_eq!(
         set_ids("01ABC, https://7tv.app/emote-sets/02DEF/ 01ABC bad-id\n03GHI?x=1"),
         ["01ABC", "02DEF", "03GHI"]
      );
      assert!(set_ids("  ").is_empty());
   }

   #[test]
   fn makes_links() {
      assert_eq!(link(&emote("a", true), 3, "png", "gif"), "https://cdn.7tv.app/emote/AAA/3x.gif");
      let still = link(&emote("b", false), 9, "png", "gif");
      assert_eq!(still, "https://cdn.7tv.app/emote/AAA/4x.webp");
      assert_eq!(link(&emote("c", false), 3, "png", "gif"), "https://cdn.7tv.app/emote/AAA/3x.png");
   }

   #[test]
   fn merges_sets() {
      let first = vec![emote("KEKW", false)];
      let second = vec![emote("KEKW", true), emote("Pog", false), emote("", false)];
      let all = merge(vec![first, second]);
      assert_eq!(all.len(), 2);
      assert!(!all[0].animated);
      let many: Vec<Emote> = (0..1100).map(|n| emote(&format!("e{n}"), false)).collect();
      assert_eq!(merge(vec![many]).len(), MAX_ROWS);
   }

   #[test]
   fn finds_emotes() {
      let all = [emote("PogChamp", false), emote("Pog", false), emote("notPog", true)];
      let names: Vec<_> = search(&all, ":pog", 5).into_iter().map(|emote| &emote.name).collect();
      assert_eq!(names, ["Pog", "PogChamp", "notPog"]);
      assert_eq!(search(&all, "pog", 1).len(), 1);
      assert!(search(&all, "zzz", 5).is_empty());
   }
}
