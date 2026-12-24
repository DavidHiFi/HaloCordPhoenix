//! The bookmark list, its links and how it is saved, with no Sunbird calls, so it tests on the
//! host.

use std::fmt::Write as _;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmark {
   pub id:      u64,
   pub channel: u64,
   /// `None` in DMs.
   pub guild:   Option<u64>,
   pub author:  String,
   pub preview: String,
   /// When it was saved, in milliseconds since 1970.
   pub saved:   u64,
}

/// `text` on one line, cut to `limit` letters with an ellipsis.
#[must_use]
pub fn preview(text: &str, limit: usize) -> String {
   let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
   if flat.chars().count() <= limit {
      return flat;
   }
   let mut cut: String = flat.chars().take(limit.saturating_sub(1)).collect();
   cut.push('…');
   cut
}

/// Where the message lives. `app` gives Discord's own link, which opens in the app.
#[must_use]
pub fn link(mark: &Bookmark, app: bool) -> String {
   let start = if app { "discord://-/channels" } else { "https://discord.com/channels" };
   let place = mark.guild.map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
   format!("{start}/{place}/{}/{}", mark.channel, mark.id)
}

/// Adds `mark` at the front, dropping an older copy of it and the oldest past `cap`.
pub fn add(list: &mut Vec<Bookmark>, mark: Bookmark, cap: usize) {
   list.retain(|old| old.id != mark.id);
   list.insert(0, mark);
   list.truncate(cap.max(1));
}

/// Removes the bookmark for message `id`. True when there was one.
pub fn remove(list: &mut Vec<Bookmark>, id: u64) -> bool {
   let before = list.len();
   list.retain(|old| old.id != id);
   list.len() != before
}

fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         letter if u32::from(letter) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(letter));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The list as JSON, ids as strings so nothing is rounded.
#[must_use]
pub fn save(list: &[Bookmark]) -> String {
   let rows: Vec<String> = list
      .iter()
      .map(|mark| {
         let guild = mark.guild.map_or_else(|| "null".to_owned(), |guild| quote(&guild.to_string()));
         format!(
            "{{\"id\":{},\"channel\":{},\"guild\":{guild},\"author\":{},\"preview\":{},\"saved\":{}}}",
            quote(&mark.id.to_string()),
            quote(&mark.channel.to_string()),
            quote(&mark.author),
            quote(&mark.preview),
            mark.saved
         )
      })
      .collect();
   format!("[{}]", rows.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn mark(id: u64) -> Bookmark {
      Bookmark {
         id,
         channel: 2,
         guild: Some(3),
         author: "sam".into(),
         preview: "hi \"you\"".into(),
         saved: 5,
      }
   }

   #[test]
   fn previews_are_one_short_line() {
      assert_eq!(preview("a\n  b", 10), "a b");
      assert_eq!(preview("abcdef", 4), "abc…");
   }

   #[test]
   fn links_go_to_the_message() {
      assert_eq!(link(&mark(1), false), "https://discord.com/channels/3/2/1");
      let dm = Bookmark {
         guild: None,
         ..mark(1)
      };
      assert_eq!(link(&dm, true), "discord://-/channels/@me/2/1");
   }

   #[test]
   fn adding_moves_to_front_and_caps() {
      let mut list = vec![mark(1), mark(2)];
      add(&mut list, mark(2), 2);
      assert_eq!(list.iter().map(|m| m.id).collect::<Vec<_>>(), vec![2, 1]);
      add(&mut list, mark(3), 2);
      assert_eq!(list.iter().map(|m| m.id).collect::<Vec<_>>(), vec![3, 2]);
      assert!(remove(&mut list, 3));
      assert!(!remove(&mut list, 3));
   }

   #[test]
   fn saves_as_json() {
      assert_eq!(
         save(&[mark(1)]),
         "[{\"id\":\"1\",\"channel\":\"2\",\"guild\":\"3\",\"author\":\"sam\",\"preview\":\"hi \\\"you\\\"\",\"saved\":5}]"
      );
      assert_eq!(save(&[]), "[]");
   }
}
