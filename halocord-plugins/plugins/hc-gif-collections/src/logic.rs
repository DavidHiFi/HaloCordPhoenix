//! GIF collections: the list, its changes and its saved form, kept apart from the host so it
//! can be tested. The saved form is the original's export file, so files move both ways.

/// Most collections kept.
pub const MOST_COLLECTIONS: usize = 100;
/// Most GIFs in one collection.
pub const MOST_GIFS: usize = 500;
/// The original refuses names of 25 characters or more.
pub const NAME_MOST: usize = 24;

const VIDEO: [&str; 9] = ["mp4", "ogg", "webm", "avi", "wmv", "flv", "mov", "mkv", "m4v"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gif {
   pub id:       String,
   pub src:      String,
   pub url:      String,
   pub width:    u32,
   pub height:   u32,
   pub added_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
   /// With its prefix, as the original keeps it.
   pub name:         String,
   pub src:          String,
   pub format:       u8,
   pub gifs:         Vec<Gif>,
   pub created_at:   Option<u64>,
   pub last_updated: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
   Name,
   Created,
   Modified,
}

/// The original's stripPrefix: everything up to the first colon after the first letter goes.
pub fn strip_prefix(name: &str) -> &str {
   let mut chars = name.char_indices();
   chars.next();
   chars.find(|(_, c)| *c == ':').map_or(name, |(at, _)| &name[at + 1..])
}

/// 2 for a video address, 1 for a picture, by the address's ending.
pub fn format_of(url: &str) -> u8 {
   let rest = url.split_once("//").map_or(url, |(_, rest)| rest);
   let path = rest.split(['?', '#']).next().unwrap_or_default();
   let path = path.split_once('/').map_or("", |(_, path)| path);
   let ending = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
   if path.contains('.') && VIDEO.contains(&ending.as_str()) { 2 } else { 1 }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collections {
   pub list: Vec<Collection>,
}

impl Collections {
   pub fn find(&self, name: &str) -> Option<&Collection> {
      self.list.iter().find(|c| c.name == name)
   }

   fn find_mut(&mut self, name: &str) -> Option<&mut Collection> {
      self.list.iter_mut().find(|c| c.name == name)
   }

   pub fn create(&mut self, name: &str, prefix: &str, gifs: Vec<Gif>, empty: &str, now: u64) -> Result<String, &'static str> {
      let name = name.trim();
      if name.is_empty() {
         return Err("A collection needs a name");
      }
      if name.chars().count() > NAME_MOST {
         return Err("Name can't be longer than 24 characters");
      }
      let full = format!("{prefix}{name}");
      if self.find(&full).is_some() {
         return Err("That collection already exists");
      }
      if self.list.len() >= MOST_COLLECTIONS {
         return Err("There are already 100 collections");
      }
      let src = gifs.last().map_or(empty, |g| g.src.as_str()).to_owned();
      self.list.push(Collection {
         name: full.clone(),
         format: format_of(&src),
         src,
         gifs,
         created_at: Some(now),
         last_updated: Some(now),
      });
      Ok(full)
   }

   pub fn add(&mut self, name: &str, gif: Gif, no_doubles: bool, now: u64) -> Result<(), &'static str> {
      let collection = self.find_mut(name).ok_or("Collection not found")?;
      if no_doubles && collection.gifs.iter().any(|g| g.url == gif.url) {
         return Err("This GIF is already in the collection");
      }
      if collection.gifs.len() >= MOST_GIFS {
         return Err("That collection already holds 500 GIFs");
      }
      collection.src = gif.src.clone();
      collection.format = format_of(&gif.src);
      collection.gifs.push(Gif { added_at: Some(now), ..gif });
      collection.last_updated = Some(now);
      Ok(())
   }

   pub fn rename(&mut self, old: &str, new: &str, prefix: &str, now: u64) -> Result<String, &'static str> {
      let new = new.trim();
      if new.is_empty() {
         return Err("A collection needs a name");
      }
      if new.chars().count() > NAME_MOST {
         return Err("Name can't be longer than 24 characters");
      }
      let full = format!("{prefix}{new}");
      if full != old && self.find(&full).is_some() {
         return Err("That collection already exists");
      }
      let collection = self.find_mut(old).ok_or("Collection not found")?;
      collection.name = full.clone();
      collection.last_updated = Some(now);
      Ok(full)
   }

   fn touch(collection: &mut Collection, empty: &str, now: u64) {
      collection.src = collection.gifs.last().map_or(empty, |g| g.src.as_str()).to_owned();
      collection.format = format_of(&collection.src);
      collection.last_updated = Some(now);
   }

   /// Takes the GIF with `id` out of whichever collection holds it.
   pub fn remove(&mut self, id: &str, empty: &str, now: u64) -> bool {
      let Some(collection) = self.list.iter_mut().find(|c| c.gifs.iter().any(|g| g.id == id)) else { return false };
      collection.gifs.retain(|g| g.id != id);
      Self::touch(collection, empty, now);
      true
   }

   pub fn delete(&mut self, name: &str) -> bool {
      let before = self.list.len();
      self.list.retain(|c| c.name != name);
      self.list.len() != before
   }

   pub fn move_gif(&mut self, id: &str, from: &str, to: &str, empty: &str, now: u64) -> Result<(), &'static str> {
      if from == to {
         return Ok(());
      }
      let source = self.list.iter().position(|c| c.name == from).ok_or("Collection not found")?;
      let target = self.list.iter().position(|c| c.name == to).ok_or("Collection not found")?;
      if self.list[target].gifs.len() >= MOST_GIFS {
         return Err("That collection already holds 500 GIFs");
      }
      let at = self.list[source].gifs.iter().position(|g| g.id == id).ok_or("Gif not found")?;
      let gif = self.list[source].gifs.remove(at);
      self.list[target].gifs.push(Gif { added_at: Some(now), ..gif });
      Self::touch(&mut self.list[source], empty, now);
      Self::touch(&mut self.list[target], empty, now);
      Ok(())
   }

   /// The order collections are shown in.
   pub fn sorted(&self, by: SortBy, descending: bool) -> Vec<usize> {
      let mut order: Vec<usize> = (0..self.list.len()).collect();
      order.sort_by(|a, b| {
         let (a, b) = (&self.list[*a], &self.list[*b]);
         let found = match by {
            SortBy::Name => strip_prefix(&a.name).to_lowercase().cmp(&strip_prefix(&b.name).to_lowercase()),
            SortBy::Created => a.created_at.unwrap_or(0).cmp(&b.created_at.unwrap_or(0)),
            SortBy::Modified => a.last_updated.unwrap_or(0).cmp(&b.last_updated.unwrap_or(0)),
         };
         if descending { found.reverse() } else { found }
      });
      order
   }

   /// The original's export file: `{"collections": [...]}`.
   pub fn encode(&self) -> String {
      let list: Vec<String> = self.list.iter().map(encode_collection).collect();
      format!("{{\"collections\":[{}]}}", list.join(","))
   }

   /// Keeps what fits the caps out of a parsed file.
   pub fn capped(mut list: Vec<Collection>) -> Self {
      list.truncate(MOST_COLLECTIONS);
      for collection in &mut list {
         collection.gifs.truncate(MOST_GIFS);
      }
      Self { list }
   }
}

pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

fn when(key: &str, at: Option<u64>) -> String {
   at.map(|at| format!(",\"{key}\":{at}")).unwrap_or_default()
}

fn encode_gif(gif: &Gif) -> String {
   format!(
      "{{\"id\":{},\"src\":{},\"url\":{},\"width\":{},\"height\":{}{}}}",
      quote(&gif.id),
      quote(&gif.src),
      quote(&gif.url),
      gif.width,
      gif.height,
      when("addedAt", gif.added_at)
   )
}

fn encode_collection(c: &Collection) -> String {
   let gifs: Vec<String> = c.gifs.iter().map(encode_gif).collect();
   format!(
      "{{\"type\":\"Category\",\"name\":{},\"src\":{},\"format\":{},\"gifs\":[{}]{}{}}}",
      quote(&c.name),
      quote(&c.src),
      c.format,
      gifs.join(","),
      when("createdAt", c.created_at),
      when("lastUpdated", c.last_updated)
   )
}

/// A new GIF id: the item prefix and a number made from the time and a counter.
pub fn new_id(prefix: &str, now: u64, count: u64) -> String {
   format!("{prefix}{now:x}-{count:x}")
}

/// `ms` since 1970 as `YYYY-MM-DD HH:MM`, shifted by `offset` seconds.
pub fn date_time(ms: u64, offset: i32) -> String {
   let secs = (ms / 1000) as i64 + i64::from(offset);
   let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest % 3600 / 60)
}

#[cfg(test)]
mod tests {
   use super::*;

   const EMPTY: &str = "https://example.com/empty.gif";

   fn gif(n: u32) -> Gif {
      Gif { id: format!("gc-item:{n}"), src: format!("https://example.com/{n}.mp4"), url: format!("https://example.com/v/{n}"), width: 4, height: 3, added_at: None }
   }

   #[test]
   fn names_and_formats() {
      assert_eq!(strip_prefix("gc:cats"), "cats");
      assert_eq!(strip_prefix("cats"), "cats");
      assert_eq!(strip_prefix(":a:b"), "b");
      assert_eq!(format_of("https://media.example.com/a/b.MP4?x=1"), 2);
      assert_eq!(format_of("https://media.example.com/a/b.gif"), 1);
      assert_eq!(format_of("https://example.com"), 1);
   }

   #[test]
   fn create_add_rename_move_remove_delete() {
      let mut all = Collections::default();
      let cats = all.create("cats", "gc:", Vec::new(), EMPTY, 1).unwrap();
      assert_eq!(all.list[0].src, EMPTY);
      assert!(all.create("cats", "gc:", Vec::new(), EMPTY, 1).is_err());
      assert!(all.create(&"x".repeat(25), "gc:", Vec::new(), EMPTY, 1).is_err());
      all.add(&cats, gif(1), true, 2).unwrap();
      assert_eq!(all.add(&cats, gif(1), true, 3), Err("This GIF is already in the collection"));
      all.add(&cats, gif(1), false, 3).unwrap();
      assert_eq!((all.list[0].gifs.len(), all.list[0].format, all.list[0].gifs[0].added_at), (2, 2, Some(2)));
      let dogs = all.create("dogs", "gc:", Vec::new(), EMPTY, 4).unwrap();
      assert!(all.rename(&cats, "dogs", "gc:", 5).is_err());
      let kittens = all.rename(&cats, "kittens", "gc:", 5).unwrap();
      all.move_gif("gc-item:1", &kittens, &dogs, EMPTY, 6).unwrap();
      assert_eq!((all.list[0].gifs.len(), all.list[1].gifs.len()), (1, 1));
      assert!(all.remove("gc-item:1", EMPTY, 7));
      assert_eq!(all.list[0].src, EMPTY, "the first holder of that id lost it");
      assert_eq!(all.sorted(SortBy::Name, false), vec![1, 0]);
      assert_eq!(all.sorted(SortBy::Created, true), vec![1, 0]);
      assert!(all.delete(&dogs) && !all.delete(&dogs));
   }

   #[test]
   fn saved_form_matches_the_original_file() {
      let mut all = Collections::default();
      let name = all.create("q\"s", "gc:", vec![gif(9)], EMPTY, 1).unwrap();
      assert_eq!(name, "gc:q\"s");
      let text = all.encode();
      assert!(text.starts_with("{\"collections\":[{\"type\":\"Category\",\"name\":\"gc:q\\\"s\""));
      assert!(text.contains("\"gifs\":[{\"id\":\"gc-item:9\""));
      assert!(text.ends_with(",\"createdAt\":1,\"lastUpdated\":1}]}"));
      let many = Collections::capped(vec![all.list[0].clone(); MOST_COLLECTIONS + 3]);
      assert_eq!(many.list.len(), MOST_COLLECTIONS);
      assert_eq!(new_id("gc-item:", 255, 1), "gc-item:ff-1");
      assert_eq!(date_time(0, 0), "1970-01-01 00:00");
      assert_eq!(date_time(1_765_411_200_000, 36_000), "2025-12-11 10:00");
   }
}
