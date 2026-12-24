//! Which attachments of a message count and the words around them, with no Sunbird calls, so it
//! tests on the host.

use std::collections::HashMap;

const MEDIA: [&str; 3] = ["image/", "video/", "audio/"];
const MEDIA_ENDINGS: [&str; 16] = [
   "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "mp4", "webm", "mov", "mkv", "mp3", "ogg",
   "wav", "flac", "m4a",
];

/// One attachment as the message has it.
#[derive(Clone, Debug, Default)]
pub struct File {
   pub name:  String,
   /// Discord's content type, like `image/png`, when it sent one.
   pub kind:  Option<String>,
   pub url:   Option<String>,
   pub proxy: Option<String>,
}

impl File {
   /// Whether it is a picture, video or sound, by its content type or else its file ending.
   #[must_use]
   pub fn media(&self) -> bool {
      if let Some(kind) = &self.kind {
         let kind = kind.to_ascii_lowercase();
         return MEDIA.iter().any(|start| kind.starts_with(start));
      }
      self
         .name
         .rsplit_once('.')
         .is_some_and(|(_, ending)| MEDIA_ENDINGS.contains(&ending.to_ascii_lowercase().as_str()))
   }

   /// The link to open: the original file, or Discord's media proxy when `proxy` is set. Falls
   /// back to the other when the preferred one is missing.
   #[must_use]
   pub fn link(&self, proxy: bool) -> Option<&str> {
      let (first, second) = if proxy { (&self.proxy, &self.url) } else { (&self.url, &self.proxy) };
      first.as_deref().or(second.as_deref()).filter(|link| !link.is_empty())
   }
}

/// The links to fetch from `files`: media only unless `all_types` is set.
#[must_use]
pub fn links(files: &[File], all_types: bool, proxy: bool) -> Vec<String> {
   files
      .iter()
      .filter(|file| all_types || file.media())
      .filter_map(|file| file.link(proxy))
      .map(str::to_owned)
      .collect()
}

/// One file to save: its name, kept apart from the others with the same name, and the links to
/// try in turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
   pub name:    String,
   pub sources: Vec<String>,
}

/// The files to save from `files`, as the original does: the preferred link first, and the other
/// link as a second try when `all_types` is set. Media only unless `all_types` is set.
#[must_use]
pub fn saves(files: &[File], all_types: bool, proxy: bool) -> Vec<Save> {
   let mut used = HashMap::new();
   files
      .iter()
      .filter(|file| all_types || file.media())
      .filter_map(|file| {
         let (first, second) = if proxy { (&file.proxy, &file.url) } else { (&file.url, &file.proxy) };
         let mut sources: Vec<String> = Vec::new();
         for link in [first.as_deref(), if all_types || first.is_none() { second.as_deref() } else { None }]
            .into_iter()
            .flatten()
            .filter(|link| !link.is_empty())
         {
            sources.push(link.to_owned());
         }
         (!sources.is_empty()).then(|| Save {
            name: unique_name(&mut used, if file.name.is_empty() { "attachment" } else { &file.name }),
            sources,
         })
      })
      .collect()
}

/// `original`, or `name_1.ext`, `name_2.ext` and so on when the same name came before.
pub fn unique_name(used: &mut HashMap<String, usize>, original: &str) -> String {
   let count = used.entry(original.to_owned()).or_insert(0);
   let seen = *count;
   *count += 1;
   if seen == 0 {
      return original.to_owned();
   }
   match original.rfind('.') {
      Some(dot) => format!("{}_{seen}{}", &original[..dot], &original[dot..]),
      None => format!("{original}_{seen}"),
   }
}

/// The pause between opening links, from the setting, kept between 0 and 5 seconds.
#[must_use]
pub fn delay(ms: f64) -> u32 {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let ms = ms.clamp(0.0, 5000.0) as u32;
   ms
}

/// `count` with `word`, plural when it is not one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

#[derive(Default)]
pub struct SaveResults {
   saved: usize,
   cancelled: usize,
   failed: usize,
}

impl SaveResults {
   pub fn record(&mut self, result: Result<bool, String>) {
      match result {
         Ok(true) => self.saved += 1,
         Ok(false) => self.cancelled += 1,
         Err(_) => self.failed += 1,
      }
   }

   pub fn summary(&self) -> String {
      if self.cancelled == 0 && self.failed == 0 {
         return format!("Downloaded {}.", plural(self.saved, "attachment"));
      }
      let total = self.saved + self.cancelled + self.failed;
      let mut summary = format!("Downloaded {} of {total} attachments.", self.saved);
      if self.cancelled > 0 {
         summary.push_str(&format!(" {} cancelled.", self.cancelled));
      }
      if self.failed > 0 {
         summary.push_str(&format!(" {} failed.", self.failed));
      }
      summary
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn file(name: &str, kind: Option<&str>) -> File {
      File {
         name:  name.to_owned(),
         kind:  kind.map(str::to_owned),
         url:   Some(format!("https://cdn.discordapp.com/{name}")),
         proxy: Some(format!("https://media.discordapp.net/{name}")),
      }
   }

   #[test]
   fn media_by_type_then_ending() {
      assert!(file("a.bin", Some("image/png")).media());
      assert!(!file("a.png", Some("application/zip")).media());
      assert!(file("clip.MP4", None).media());
      assert!(!file("setup.exe", None).media());
      assert!(!file("noending", None).media());
   }

   #[test]
   fn media_only_unless_all_types() {
      let files = [file("a.png", None), file("b.zip", None)];
      assert_eq!(links(&files, false, false), ["https://cdn.discordapp.com/a.png"]);
      assert_eq!(links(&files, true, true).len(), 2);
      assert_eq!(links(&files, false, true), ["https://media.discordapp.net/a.png"]);
   }

   #[test]
   fn falls_back_to_the_other_link() {
      let only_proxy = File {
         name:  "a.png".to_owned(),
         kind:  None,
         url:   None,
         proxy: Some("p".to_owned()),
      };
      assert_eq!(only_proxy.link(false), Some("p"));
      assert_eq!(File::default().link(true), None);
   }

   #[test]
   fn saves_keep_names_apart() {
      let files = [file("a.png", None), file("a.png", None), file("b", Some("image/gif")), file("b", Some("image/gif"))];
      let names: Vec<String> = saves(&files, false, true).into_iter().map(|save| save.name).collect();
      assert_eq!(names, ["a.png", "a_1.png", "b", "b_1"]);
   }

   #[test]
   fn saves_try_the_original_file_only_for_all_types() {
      let files = [file("a.png", None), file("b.zip", None)];
      let media = saves(&files, false, true);
      assert_eq!(media.len(), 1);
      assert_eq!(media[0].sources, ["https://media.discordapp.net/a.png"]);
      let all = saves(&files, true, true);
      assert_eq!(all[1].sources, ["https://media.discordapp.net/b.zip", "https://cdn.discordapp.com/b.zip"]);
      let missing = File { name: String::new(), kind: None, url: Some("u".to_owned()), proxy: None };
      assert_eq!(saves(&[missing], true, true)[0], Save { name: "attachment".to_owned(), sources: vec!["u".to_owned()] });
   }

   #[test]
   fn words() {
      assert_eq!(plural(1, "attachment"), "1 attachment");
      assert_eq!(plural(3, "attachment"), "3 attachments");
      assert_eq!(delay(-1.0), 0);
      assert_eq!(delay(9e9), 5000);
   }

   #[test]
   fn saves_count_cancelled_dialogs_separately() {
      let mut results = SaveResults::default();
      results.record(Ok(true));
      assert_eq!(results.summary(), "Downloaded 1 attachment.");
      results.record(Ok(false));
      assert_eq!(results.summary(), "Downloaded 1 of 2 attachments. 1 cancelled.");
      results.record(Err("save failed".to_owned()));
      assert_eq!(results.summary(), "Downloaded 1 of 3 attachments. 1 cancelled. 1 failed.");
   }
}
