//! The judgement calls of NotifyUserChanges, kept free of host calls so they test on the host.

/// Every ID in a list typed by hand, split on commas, spaces or new lines.
pub fn parse_ids(text: &str) -> Vec<u64> {
   let mut ids: Vec<u64> = text
      .split(|c: char| c == ',' || c.is_whitespace())
      .filter_map(|part| part.trim().trim_start_matches("<@").trim_end_matches('>').parse().ok())
      .filter(|id| *id > 0)
      .collect();
   ids.sort_unstable();
   ids.dedup();
   ids
}

/// The watch list as storage keeps it: IDs as strings, so no reader rounds them.
pub fn encode(ids: &[u64]) -> String {
   let quoted: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
   format!("[{}]", quoted.join(","))
}

pub fn decode(json: &str) -> Vec<u64> {
   parse_ids(&json.replace(['[', ']', '"'], " "))
}

/// Discord's status names as people say them.
pub fn status_word(status: &str) -> &str {
   match status {
      "online" => "online",
      "idle" => "idle",
      "dnd" => "on Do Not Disturb",
      "offline" | "invisible" => "offline",
      "streaming" => "streaming",
      other => other,
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
   Joined,
   Moved,
   Left,
}

/// What a voice update means, given where they were, where they are, and where you sit.
pub fn voice_change(old: Option<u64>, new: Option<u64>, mine: Option<u64>, skip_mine: bool, moves: bool) -> Option<Voice> {
   if old == new {
      return None;
   }
   if skip_mine && new.is_some() && new == mine {
      return None;
   }
   match (old, new) {
      (None, Some(_)) => Some(Voice::Joined),
      (Some(_), Some(_)) => moves.then_some(Voice::Moved),
      (Some(_), None) => Some(Voice::Left),
      (None, None) => None,
   }
}

pub fn voice_text(change: Voice, channel: Option<&str>) -> String {
   let into = channel.map(|name| format!(" {name}")).unwrap_or_else(|| " a voice channel".to_owned());
   match change {
      Voice::Joined => format!("joined{into}"),
      Voice::Moved => format!("moved to{into}"),
      Voice::Left => "left voice".to_owned(),
   }
}

/// The first `limit` characters of a message, on one line, with an ellipsis when cut.
pub fn preview(content: &str, limit: usize) -> String {
   let flat = content.split_whitespace().collect::<Vec<_>>().join(" ");
   if flat.chars().count() <= limit {
      return flat;
   }
   let cut: String = flat.chars().take(limit).collect();
   format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_ids_however_typed() {
      assert_eq!(parse_ids("3, 1 <@2>\n1, junk, 0"), [1, 2, 3]);
      assert!(parse_ids("").is_empty());
   }

   #[test]
   fn storage_round_trip() {
      let ids = [175928847299117063, 5];
      assert_eq!(encode(&ids), "[\"175928847299117063\",\"5\"]");
      assert_eq!(decode(&encode(&ids)), [5, 175928847299117063]);
      assert!(decode("[]").is_empty());
   }

   #[test]
   fn voice_changes() {
      assert_eq!(voice_change(None, Some(1), None, true, true), Some(Voice::Joined));
      assert_eq!(voice_change(Some(1), Some(2), None, true, true), Some(Voice::Moved));
      assert_eq!(voice_change(Some(1), Some(2), None, true, false), None);
      assert_eq!(voice_change(Some(1), None, None, true, true), Some(Voice::Left));
      assert_eq!(voice_change(None, Some(7), Some(7), true, true), None);
      assert_eq!(voice_change(None, Some(7), Some(7), false, true), Some(Voice::Joined));
      assert_eq!(voice_change(Some(1), Some(1), None, true, true), None);
      assert_eq!(voice_text(Voice::Joined, Some("General")), "joined General");
      assert_eq!(voice_text(Voice::Moved, None), "moved to a voice channel");
   }

   #[test]
   fn previews() {
      assert_eq!(preview("hi\n  there", 200), "hi there");
      assert_eq!(preview("abcdef", 3), "abc…");
      assert_eq!(status_word("dnd"), "on Do Not Disturb");
   }
}
