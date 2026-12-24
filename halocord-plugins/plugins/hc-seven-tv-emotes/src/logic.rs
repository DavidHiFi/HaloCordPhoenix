//! 7TV emote sets turned into names and links. Kept free of the SDK so it tests on the host.

/// The host takes at most this many `:` rows from one plugin.
pub const MAX_ROWS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emote {
   pub name:     String,
   /// Like `https://cdn.7tv.app/emote/<id>`.
   pub host:     String,
   pub animated: bool,
   /// File names 7TV has for it, like `3x.webp` and `3x_static.webp`.
   pub files:    Vec<String>,
   /// How large its smallest file is, in pixels.
   pub size:     (u32, u32),
}

/// One emote set, with its owner's picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
   pub id:     String,
   pub name:   String,
   pub avatar: String,
   pub emotes: Vec<Emote>,
}

/// How an emote's file is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look<'a> {
   /// 1 to 4.
   pub scale:  u8,
   pub still:  &'a str,
   pub moving: &'a str,
   /// Whether a moving emote moves, or shows its first frame.
   pub moves:  bool,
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

/// Whether `id` is shaped like one of 7TV's: 24 or 26 letters and digits, without i, l, o and u.
pub fn valid(id: &str) -> bool {
   matches!(id.len(), 24 | 26)
      && id.chars().all(|letter| {
         letter.is_ascii_alphanumeric() && !matches!(letter.to_ascii_lowercase(), 'i' | 'l' | 'o' | 'u')
      })
}

fn https(url: &str) -> String {
   if url.starts_with("//") { format!("https:{url}") } else { url.to_owned() }
}

/// The address of `emote` as `look` wants it, or in WebP, which every emote has, when 7TV has no
/// file like that.
pub fn link(emote: &Emote, look: Look<'_>) -> String {
   let scale = look.scale.clamp(1, 4);
   let (part, format) = match (emote.animated, look.moves) {
      (true, true) => ("", look.moving),
      (true, false) => ("_static", look.still),
      (false, _) => ("", look.still),
   };
   let wanted = format!("{scale}x{part}.{format}");
   let file = if emote.files.contains(&wanted) { wanted } else { format!("{scale}x{part}.webp") };
   format!("{}/{file}", https(emote.host.trim_end_matches('/')))
}

/// An owner's picture at `scale`. 7TV's own pictures come in sizes, others are used as they are.
pub fn avatar(url: &str, scale: u8) -> String {
   let url = https(url);
   if !url.starts_with("https://cdn.7tv.app/") {
      return url;
   }
   match url.rsplit_once('/') {
      Some((folder, _)) => format!("{folder}/{}x_static.webp", scale.clamp(1, 4)),
      None => url,
   }
}

/// How large the picker draws `emote`: a quarter over its smallest file, cut to fit a cell.
pub fn drawn(emote: &Emote) -> (u32, u32) {
   const MOST: u32 = 88;
   let (width, height) = (emote.size.0.max(1) * 5 / 4, emote.size.1.max(1) * 5 / 4);
   if width <= MOST { (width.max(1), height.max(1)) } else { (MOST, (height * MOST / width).max(1)) }
}

/// The name an emote's file is uploaded with, like `KEKW_3x.webp`.
pub fn file_name(name: &str, link: &str) -> String {
   let name: String = name
      .chars()
      .map(|letter| if letter.is_ascii_alphanumeric() || "-_".contains(letter) { letter } else { '_' })
      .collect();
   match link.rsplit('/').next() {
      Some(file) if !file.is_empty() => format!("{name}_{file}"),
      _ => name,
   }
}

/// A name short enough for the button under an emote.
pub fn short(name: &str) -> String {
   if name.chars().count() <= 11 {
      return name.to_owned();
   }
   name.chars().take(10).chain(['…']).collect()
}

/// Every emote holding `typed` in its name, set by set, as set and emote numbers.
pub fn matching(sets: &[Set], typed: &str) -> Vec<(usize, usize)> {
   let typed = typed.trim().to_lowercase();
   sets
      .iter()
      .enumerate()
      .flat_map(|(at, set)| set.emotes.iter().enumerate().map(move |(emote, found)| (at, emote, found)))
      .filter(|(_, _, found)| found.name.to_lowercase().contains(&typed))
      .map(|(at, emote, _)| (at, emote))
      .collect()
}

/// The message that carries an emote's file, without any text.
pub fn payload(file_name: &str) -> String {
   // `file_name` holds letters, digits, dots, dashes and underscores only.
   format!("{{\"content\":\"\",\"attachments\":[{{\"id\":0,\"filename\":\"{file_name}\"}}]}}")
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
         size: (32, 32),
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
      let look = Look { scale: 3, still: "png", moving: "gif", moves: true };
      assert_eq!(link(&emote("a", true), look), "https://cdn.7tv.app/emote/AAA/3x.gif");
      assert_eq!(link(&emote("b", false), Look { scale: 9, ..look }), "https://cdn.7tv.app/emote/AAA/4x.webp");
      assert_eq!(link(&emote("c", false), look), "https://cdn.7tv.app/emote/AAA/3x.png");
      let frozen = link(&emote("d", true), Look { moves: false, ..look });
      assert_eq!(frozen, "https://cdn.7tv.app/emote/AAA/3x_static.webp");
      assert_eq!(file_name("a b", &frozen), "a_b_3x_static.webp");
      let sent = r#"{"content":"","attachments":[{"id":0,"filename":"a.webp"}]}"#;
      assert_eq!(payload("a.webp"), sent);
   }

   #[test]
   fn checks_ids() {
      assert!(valid("01FHPDFPMG000DWASEV07BSCYM"));
      assert!(!valid("01FHPDFPMG000DWASEV07BSCYL"));
      assert!(!valid("global"));
   }

   #[test]
   fn sizes_pictures() {
      let seven = "//cdn.7tv.app/user/A/profile-picture/B/4x.gif";
      assert_eq!(avatar(seven, 2), "https://cdn.7tv.app/user/A/profile-picture/B/2x_static.webp");
      assert_eq!(avatar("https://a.example/b.png", 2), "https://a.example/b.png");
      assert_eq!(drawn(&emote("a", false)), (40, 40));
      assert_eq!(drawn(&Emote { size: (128, 32), ..emote("wide", false) }), (88, 22));
      assert_eq!(short("PogChampion12"), "PogChampio…");
   }

   #[test]
   fn searches_every_set() {
      let set = |emotes| Set { id: String::new(), name: String::new(), avatar: String::new(), emotes };
      let sets = [set(vec![emote("Pog", false)]), set(vec![emote("x", false), emote("notPOG", false)])];
      assert_eq!(matching(&sets, " pog "), [(0, 0), (1, 1)]);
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
