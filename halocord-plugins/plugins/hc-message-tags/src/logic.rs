//! Tagged message records, the tag toggle and the /tags list.

/// One tagged message, kept on this PC only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
   pub id:      u64,
   pub channel: u64,
   pub guild:   Option<u64>,
   pub author:  String,
   pub content: String,
   pub tags:    Vec<String>,
   pub time:    u64,
}

/// Discord's reply limit.
pub const LIMIT: usize = 2000;

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

impl Entry {
   /// The record as JSON for storage. Ids are strings so they survive as exact numbers.
   #[must_use]
   pub fn to_json(&self) -> String {
      let tags: Vec<String> = self.tags.iter().map(|tag| quoted(tag)).collect();
      format!(
         r#"{{"id":"{}","channel":"{}","guild":{},"author":{},"content":{},"tags":[{}],"time":{}}}"#,
         self.id,
         self.channel,
         self.guild.map_or_else(|| "null".to_owned(), |guild| format!("\"{guild}\"")),
         quoted(&self.author),
         quoted(&self.content),
         tags.join(","),
         self.time
      )
   }

   /// A link Discord turns into a jump to the message.
   #[must_use]
   pub fn link(&self) -> String {
      let guild = self.guild.map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
      format!("https://discord.com/channels/{guild}/{}/{}", self.channel, self.id)
   }
}

/// The first `most` characters of `text` on one line, with an ellipsis when cut.
#[must_use]
pub fn snippet(text: &str, most: usize) -> String {
   let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
   if line.chars().count() <= most {
      return line;
   }
   let cut: String = line.chars().take(most.saturating_sub(3)).collect();
   format!("{}...", cut.trim_end())
}

/// `tags` with `tag` added, or taken away when it's there. Case-insensitive match.
#[must_use]
pub fn toggle(tags: &[String], tag: &str) -> (Vec<String>, bool) {
   let had = tags.iter().any(|known| known.eq_ignore_ascii_case(tag));
   let mut out: Vec<String> = tags.iter().filter(|known| !known.eq_ignore_ascii_case(tag)).cloned().collect();
   if !had {
      out.push(tag.to_owned());
   }
   (out, !had)
}

/// A comma or line separated list, trimmed, empties and repeats dropped.
#[must_use]
pub fn list(text: &str) -> Vec<String> {
   let mut out: Vec<String> = Vec::new();
   for word in text.split([',', '\n']).map(str::trim).filter(|word| !word.is_empty()) {
      if !out.iter().any(|known| known.eq_ignore_ascii_case(word)) {
         out.push(word.to_owned());
      }
   }
   out
}

/// The /tags reply: newest first, filtered by tag and text, cut to fit one message.
#[must_use]
pub fn report(entries: &[Entry], tag: Option<&str>, search: Option<&str>, preview: usize) -> String {
   let needle = search.map(str::to_lowercase).filter(|needle| !needle.trim().is_empty());
   let mut shown: Vec<&Entry> = entries
      .iter()
      .filter(|entry| tag.is_none_or(|tag| entry.tags.iter().any(|known| known.eq_ignore_ascii_case(tag))))
      .filter(|entry| {
         needle.as_ref().is_none_or(|needle| {
            entry.author.to_lowercase().contains(needle) || entry.content.to_lowercase().contains(needle)
         })
      })
      .collect();
   if shown.is_empty() {
      return if entries.is_empty() {
         "No tagged messages yet. Open a message's menu and pick Tags.".to_owned()
      } else {
         "Nothing matches.".to_owned()
      };
   }
   shown.sort_by(|a, b| b.time.cmp(&a.time).then(b.id.cmp(&a.id)));
   let mut out = format!("**Tagged messages** ({} of {})", shown.len(), entries.len());
   for (listed, entry) in shown.iter().enumerate() {
      let text = if entry.content.trim().is_empty() { "(no text)".to_owned() } else { snippet(&entry.content, preview) };
      let line = format!("\n[{}] **{}**: {} {}", entry.tags.join(", "), entry.author, text.replace('`', "'"), entry.link());
      let tail = format!("\n...and {} more", shown.len() - listed);
      if out.len() + line.len() + tail.len() > LIMIT {
         out.push_str(&tail);
         return out;
      }
      out.push_str(&line);
   }
   out
}

/// `#rgb` or `#rrggbb` as ARGB. Empty or bad text gives Discord's own colour.
#[must_use]
pub fn color(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let value = u32::from_str_radix(hex, 16).ok()?;
   match hex.len() {
      3 => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         Some(0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
      },
      6 => Some(0xFF00_0000 | value),
      _ => None,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn entry(id: u64, tags: &[&str], content: &str, time: u64) -> Entry {
      Entry {
         id,
         channel: 2,
         guild: (id % 2 == 0).then_some(9),
         author: "ann".to_owned(),
         content: content.to_owned(),
         tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
         time,
      }
   }

   #[test]
   fn toggles_and_lists() {
      let (tags, added) = toggle(&["TODO".to_owned()], "todo");
      assert!(tags.is_empty() && !added);
      let (tags, added) = toggle(&tags, "Funny");
      assert_eq!((tags, added), (vec!["Funny".to_owned()], true));
      assert_eq!(list("TODO, todo,\nFunny, "), ["TODO", "Funny"]);
      assert_eq!(snippet("a  b\nc", 10), "a b c");
      assert_eq!(snippet("abcdefghijkl", 8), "abcde...");
      assert_eq!(color("#f80"), Some(0xFFFF_8800));
      assert_eq!(color("123456"), Some(0xFF12_3456));
      assert_eq!(color(""), None);
   }

   #[test]
   fn writes_json_and_links() {
      let one = entry(1, &["A\"b"], "hi\n", 5);
      assert_eq!(
         one.to_json(),
         r#"{"id":"1","channel":"2","guild":null,"author":"ann","content":"hi\n","tags":["A\"b"],"time":5}"#
      );
      assert_eq!(one.link(), "https://discord.com/channels/@me/2/1");
      assert_eq!(entry(4, &[], "", 0).link(), "https://discord.com/channels/9/2/4");
   }

   #[test]
   fn reports_newest_first_and_fits() {
      let all = vec![entry(1, &["TODO"], "old", 1), entry(2, &["Funny"], "new joke", 2)];
      let text = report(&all, None, None, 80);
      assert!(text.find("new joke").unwrap() < text.find("old").unwrap());
      assert!(!report(&all, Some("todo"), None, 80).contains("joke"));
      assert_eq!(report(&all, None, Some("zzz"), 80), "Nothing matches.");
      assert!(report(&[], None, None, 80).starts_with("No tagged"));
      let many: Vec<Entry> = (0..200).map(|id| entry(id, &["TODO"], &"x".repeat(100), id)).collect();
      let text = report(&many, None, None, 100);
      assert!(text.len() <= LIMIT && text.ends_with("more"));
   }
}
