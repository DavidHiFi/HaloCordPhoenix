//! Finding bare Discord ids in a message and turning them into mentions or links.

/// What a bare id turned out to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
   User,
   Channel,
   Role,
   Message,
}

/// What a found id becomes.
pub fn replacement(kind: Kind, id: u64, channel: u64, guild: Option<u64>) -> String {
   match kind {
      Kind::User => format!("<@{id}>"),
      Kind::Channel => format!("<#{id}>"),
      Kind::Role => format!("<@&{id}>"),
      Kind::Message => match guild {
         Some(guild) => format!("https://discord.com/channels/{guild}/{channel}/{id}"),
         None => format!("https://discord.com/channels/@me/{channel}/{id}"),
      },
   }
}

/// Whether the message should be left alone: TestCord skips any that already mention.
pub fn already_mentions(content: &str) -> bool {
   content.contains("<@") || content.contains("<#")
}

fn word(ch: char) -> bool {
   ch.is_ascii_alphanumeric() || ch == '_'
}

/// The ids in `content` as (byte start, byte end, id), whole words of `min` to `max` digits
/// that are not part of a mention, a link or an @ or # name.
pub fn find(content: &str, min: usize, max: usize) -> Vec<(usize, usize, u64)> {
   let chars: Vec<(usize, char)> = content.char_indices().collect();
   let mut found = Vec::new();
   let mut at = 0;
   while at < chars.len() {
      if !word(chars[at].1) {
         at += 1;
         continue;
      }
      let start = at;
      while at < chars.len() && word(chars[at].1) {
         at += 1;
      }
      let run = &chars[start..at];
      if run.len() < min || run.len() > max || !run.iter().all(|(_, ch)| ch.is_ascii_digit()) {
         continue;
      }
      let before: String = chars[start.saturating_sub(5)..start].iter().map(|(_, ch)| ch).collect();
      let after: String = chars[at..(at + 5).min(chars.len())].iter().map(|(_, ch)| ch).collect();
      let in_context = before.contains("<@")
         || before.contains("<#")
         || before.contains([':', '/', '.'])
         || after.contains([':', '/', '.'])
         || before.ends_with(['@', '#'])
         || after.starts_with(['@', '#']);
      if in_context {
         continue;
      }
      let byte_start = run[0].0;
      let byte_end = chars.get(at).map_or(content.len(), |(index, _)| *index);
      if let Ok(id) = content[byte_start..byte_end].parse() {
         found.push((byte_start, byte_end, id));
      }
   }
   found
}

/// `content` with each found id swapped for what `pick` makes of it, or `None` when nothing changed.
pub fn translate(content: &str, min: usize, max: usize, mut pick: impl FnMut(u64) -> Option<String>) -> Option<String> {
   let mut out = String::with_capacity(content.len());
   let mut last = 0;
   let mut changed = false;
   for (start, end, id) in find(content, min, max) {
      if let Some(swap) = pick(id) {
         out.push_str(&content[last..start]);
         out.push_str(&swap);
         last = end;
         changed = true;
      }
   }
   if !changed {
      return None;
   }
   out.push_str(&content[last..]);
   Some(out)
}

/// A table key, zero padded, back to an id.
pub fn key_id(key: &str) -> Option<u64> {
   key.rsplit(':').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
   use super::*;

   const USER: u64 = 123_456_789_012_345_678;

   #[test]
   fn finds_bare_ids() {
      let text = format!("ask {USER} about it");
      assert_eq!(find(&text, 17, 19), vec![(4, 22, USER)]);
   }

   #[test]
   fn skips_ids_in_context() {
      for text in [
         format!("<@{USER}>"),
         format!("https://discord.com/channels/1/{USER}"),
         format!("@{USER}"),
         format!("{USER}#"),
         format!("x{USER}"),
         format!("{USER}99"),
         "12345".to_owned(),
      ] {
         assert!(find(&text, 17, 19).is_empty(), "{text}");
      }
   }

   #[test]
   fn translates_every_known_id() {
      let text = format!("{USER} and {USER}, not 11111111111111111");
      let out = translate(&text, 17, 19, |id| (id == USER).then(|| replacement(Kind::User, id, 1, None)));
      assert_eq!(out.unwrap(), format!("<@{USER}> and <@{USER}>, not 11111111111111111"));
   }

   #[test]
   fn leaves_unknown_alone() {
      assert_eq!(translate("id 11111111111111111", 17, 19, |_| None), None);
   }

   #[test]
   fn message_links() {
      assert_eq!(replacement(Kind::Message, 5, 6, Some(7)), "https://discord.com/channels/7/6/5");
      assert_eq!(replacement(Kind::Message, 5, 6, None), "https://discord.com/channels/@me/6/5");
      assert_eq!(replacement(Kind::Role, 5, 6, None), "<@&5>");
      assert_eq!(replacement(Kind::Channel, 5, 6, None), "<#5>");
   }

   #[test]
   fn works_around_wide_characters() {
      let text = format!("é {USER} ✓");
      let out = translate(&text, 17, 19, |id| Some(format!("<@{id}>"))).unwrap();
      assert_eq!(out, format!("é <@{USER}> ✓"));
   }

   #[test]
   fn keys() {
      assert_eq!(key_id("00000000000000000042"), Some(42));
      assert_eq!(key_id("00000000000000000001:00000000000000000042"), Some(42));
      assert_eq!(key_id("x"), None);
   }

   #[test]
   fn mentions_skip() {
      assert!(already_mentions("hi <@1>"));
      assert!(!already_mentions("hi"));
   }
}
