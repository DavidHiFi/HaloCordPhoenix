//! Plain parts of Draft Navigator: reading a cached draft row, filtering and
//! the texts shown.

/// One unsent draft as Discord's cache holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
   pub channel: u64,
   pub text:    String,
   /// Milliseconds since 1970, 0 when the row has no time.
   pub at:      u64,
}

/// A draft with the names it is shown under.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
   pub draft:    Draft,
   pub guild:    Option<u64>,
   pub name:     String,
   pub location: String,
   /// False when the channel is not in the cache, so Jump is off.
   pub known:    bool,
}

const TEXT_FIELDS: [&str; 4] = ["draft", "content", "text", "message"];
const CHANNEL_FIELDS: [&str; 2] = ["channel_id", "channelId"];
const TIME_FIELDS: [&str; 4] = ["timestamp", "updated_at", "updatedAt", "last_updated"];
const PAGE_SIZE: usize = 100;

/// The last id-sized run of digits in a cache key such as
/// `<account>:<channel>`, skipping short parts like a draft kind.
pub fn key_id(key: &str) -> Option<u64> {
   key.rsplit(|c: char| !c.is_ascii_digit())
      .find(|part| part.len() >= 15)
      .and_then(id)
}

fn id(raw: &str) -> Option<u64> {
   raw.trim_matches('"').parse().ok().filter(|&id| id != 0)
}

/// Returns the guild and channel from a Phoenix channel cache key, with 0 for
/// private channels.
pub fn channel_key(key: &str) -> Option<(u64, u64)> {
   let (guild, channel) = key.split_once(':')?;
   Some((guild.parse().ok()?, id(channel)?))
}

/// Discord keeps thread-starter drafts beside message drafts; only message
/// drafts are listed.
fn message_kind(kind: &str) -> bool {
   let kind = kind.trim_matches('"');
   kind == "0"
      || kind.eq_ignore_ascii_case("channelmessage")
      || kind.eq_ignore_ascii_case("channel_message")
}

/// Reads a draft from its cache key and its JSON value, already split into
/// fields by the caller: `text` is a plain JSON string value, `fields` the
/// object's top-level members as raw text.
pub fn draft(key: &str, text: Option<&str>, fields: &[(String, String)]) -> Option<Draft> {
   let field = |names: &[&str]| {
      names.iter().find_map(|&key| {
         fields
            .iter()
            .find(|(name, value)| name == key && !value.is_empty())
            .map(|(_, value)| value.as_str())
      })
   };
   if !field(&["draft_type", "draftType", "type"]).is_none_or(message_kind) {
      return None;
   }
   let body = text.or_else(|| field(&TEXT_FIELDS))?;
   if body.trim().is_empty() {
      return None;
   }
   let channel = field(&CHANNEL_FIELDS)
      .and_then(id)
      .or_else(|| key_id(key))?;
   let at = field(&TIME_FIELDS)
      .and_then(|time| time.parse::<f64>().ok())
      .map_or(0, millis);
   Some(Draft {
      channel,
      text: body.to_owned(),
      at,
   })
}

/// Seconds or milliseconds to milliseconds.
fn millis(time: f64) -> u64 {
   if !time.is_finite() || time <= 0.0 {
      0
   } else if time < 1.0e11 {
      (time * 1000.0) as u64
   } else {
      time as u64
   }
}

/// Newest first, then by channel id as text, as in the original.
pub fn sort(list: &mut [Entry]) {
   list.sort_by_cached_key(|entry| {
      (
         std::cmp::Reverse(entry.draft.at),
         entry.draft.channel.to_string(),
      )
   });
}

/// Lowercase once per open, then search without recopying draft bodies on every
/// keypress.
pub fn search_fields(entry: &Entry) -> [String; 4] {
   [
      entry.name.to_lowercase(),
      entry.location.to_lowercase(),
      entry.draft.text.to_lowercase(),
      entry.draft.channel.to_string(),
   ]
}

/// Keep each row's position in the entire list as its identity during
/// filtering.
pub fn matching_indices(fields: &[[String; 4]], query: &str) -> Vec<usize> {
   let query = query.trim().to_lowercase();
   fields
      .iter()
      .enumerate()
      .filter(|(_, fields)| query.is_empty() || fields.iter().any(|field| field.contains(&query)))
      .map(|(index, _)| index)
      .collect()
}

/// Mount a bounded window of the matching drafts, with room to browse the
/// entire list.
pub fn page(matches: &[usize], requested: usize) -> (usize, &[usize], bool) {
   let last = matches.len().saturating_sub(1) / PAGE_SIZE;
   let page = requested.min(last);
   let start = page * PAGE_SIZE;
   let end = start.saturating_add(PAGE_SIZE).min(matches.len());
   (page, &matches[start..end], page < last)
}

/// Only a visible, available draft in the same account can be opened.
pub fn jump_target(
   entries: &[Entry],
   shown: &[usize],
   index: usize,
   account: Option<u64>,
   current: Option<u64>,
) -> Option<(Option<u64>, u64)> {
   if account.is_none() || account != current || shown.binary_search(&index).is_err() {
      return None;
   }
   let entry = entries.get(index)?;
   entry.known.then_some((entry.guild, entry.draft.channel))
}

/// The name and place of a channel that is not in the cache.
pub fn unknown(channel: u64) -> (String, String) {
   (
      format!("Unknown channel ({channel})"),
      "Channel unavailable".to_owned(),
   )
}

/// "3 drafts", or "1 of 3 drafts" while searching.
pub fn count(shown: usize, total: usize, searching: bool) -> String {
   let noun = if total == 1 { "draft" } else { "drafts" };
   if searching {
      format!("{shown} of {total} {noun}")
   } else {
      format!("{total} {noun}")
   }
}

/// Preserves whitespace and limits the preview to UTF-16 units without
/// splitting a character.
pub fn preview(text: &str, limit: usize) -> String {
   let mut units = 0;
   for (index, ch) in text.char_indices() {
      units += ch.len_utf16();
      if units > limit {
         return format!("{}…", &text[..index]);
      }
   }
   text.to_owned()
}

/// "Server / Category", or just the server when the channel has no category.
pub fn place(server: &str, category: Option<&str>) -> String {
   match category.filter(|name| !name.is_empty()) {
      Some(category) => format!("{server} / {category}"),
      None => server.to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn f(name: &str, value: &str) -> (String, String) {
      (name.to_owned(), value.to_owned())
   }

   fn entry(channel: u64, guild: Option<u64>, name: &str, location: &str, body: &str) -> Entry {
      Entry {
         draft: Draft {
            channel,
            text: body.into(),
            at: 0,
         },
         guild,
         name: name.into(),
         location: location.into(),
         known: true,
      }
   }

   #[test]
   fn key_takes_last_id() {
      assert_eq!(
         key_id("00000000000000000001:01234567890123456789"),
         Some(1_234_567_890_123_456_789)
      );
      assert_eq!(
         key_id("1234567890123456789:0"),
         Some(1_234_567_890_123_456_789)
      );
      assert_eq!(key_id("42"), None);
      assert_eq!(key_id("drafts"), None);
   }

   #[test]
   fn routes_by_the_guild_in_the_cache_key() {
      assert_eq!(
         channel_key("00000000000000000042:00000000000000000009"),
         Some((42, 9))
      );
      assert_eq!(
         channel_key("00000000000000000000:00000000000000000009"),
         Some((0, 9))
      );
      assert_eq!(channel_key("42:0"), None);
      assert_eq!(channel_key("42:9:1"), None);
   }

   #[test]
   fn reads_object_and_string_rows() {
      const ID: &str = "1:111111111111111111";
      let got = draft(ID, None, &[
         f("content", "hello"),
         f("timestamp", "1700000000"),
      ])
      .unwrap();
      assert_eq!(got, Draft {
         channel: 111_111_111_111_111_111,
         text:    "hello".into(),
         at:      1_700_000_000_000,
      });
      let got = draft("x", None, &[f("channel_id", "\"9\""), f("text", "yo")]).unwrap();
      assert_eq!(got.channel, 9);
      assert_eq!(draft(ID, Some("plain"), &[]).unwrap().text, "plain");
      assert_eq!(draft(ID, None, &[f("content", "  ")]), None);
      assert_eq!(draft(ID, None, &[f("content", "hi"), f("type", "1")]), None);
      assert!(draft(ID, None, &[f("content", "hi"), f("type", "0")]).is_some());
      assert!(draft("42", Some("no channel"), &[]).is_none());
   }

   #[test]
   fn uses_the_message_draft_and_skips_thread_starters_regardless_of_field_order() {
      const KEY: &str = "1234567890123456789";
      let fields = [
         f("content", "ignored"),
         f("draft", "  unsent\n"),
         f("draftType", "ChannelMessage"),
      ];
      assert_eq!(draft(KEY, None, &fields).unwrap().text, "  unsent\n");
      let thread = [
         f("type", "0"),
         f("draft", "thread title"),
         f("draft_type", "1"),
      ];
      assert!(draft(KEY, None, &thread).is_none());
      let malformed = [
         f("content", "hello"),
         f("channel_id", "0"),
         f("timestamp", "inf"),
      ];
      let parsed = draft(KEY, None, &malformed).unwrap();
      assert_eq!((parsed.channel, parsed.at), (1_234_567_890_123_456_789, 0));
   }

   #[test]
   fn sorts_newest_then_by_channel_id_text() {
      let mut list = [
         entry(9, None, "First DM", "Direct message", "Hi"),
         entry(10, None, "Group DM", "Group message", "Hi"),
         entry(11, Some(4), "#chat", "Friends", "Hi"),
      ];
      list[2].draft.at = 1_700_000_000_000;
      sort(&mut list);
      assert_eq!(list.map(|entry| entry.draft.channel), [11, 10, 9]);
   }

   #[test]
   fn search_keeps_jump_targets_stable_and_only_opens_available_matches() {
      let mut entries = [
         entry(1, Some(2), "#general", "Friends / Chat", "Pizza tonight?"),
         entry(3, None, "François", "Direct message", "PIZZA tomorrow?"),
         entry(
            4,
            None,
            "Unknown channel (4)",
            "Channel unavailable",
            "Pizza",
         ),
      ];
      entries[2].known = false;
      let fields: Vec<_> = entries.iter().map(search_fields).collect();
      let account = Some(10);
      let all = matching_indices(&fields, "  PIZZA ");
      assert_eq!(all, [0, 1, 2]);
      assert_eq!(
         jump_target(&entries, &all, 0, account, account),
         Some((Some(2), 1))
      );
      assert_eq!(jump_target(&entries, &all, 2, account, account), None);
      assert_eq!(jump_target(&entries, &all, 1, account, Some(20)), None);

      let filtered = matching_indices(&fields, "  FRANÇOIS ");
      assert_eq!(filtered, [1]);
      assert_eq!(jump_target(&entries, &filtered, 0, account, account), None);
      assert_eq!(
         jump_target(&entries, &filtered, 1, account, account),
         Some((None, 3))
      );
      assert_eq!(matching_indices(&fields, "/ chat"), [0]);
      assert_eq!(matching_indices(&fields, "3"), [1]);
      assert!(matching_indices(&fields, "tacos").is_empty());
   }

   #[test]
   fn counts_all_matches_even_when_the_query_leaves_the_list_unchanged() {
      assert_eq!(count(0, 0, false), "0 drafts");
      assert_eq!(count(0, 0, true), "0 of 0 drafts");
      assert_eq!(count(3, 3, false), "3 drafts");
      assert_eq!(count(3, 3, true), "3 of 3 drafts");
      assert_eq!(count(1, 3, true), "1 of 3 drafts");
      assert_eq!(count(1, 1, false), "1 draft");
      assert_eq!(count(0, 1, true), "0 of 1 draft");
   }

   #[test]
   fn browses_later_matches_without_renumbering_their_jump_targets() {
      let matches: Vec<_> = (0..(PAGE_SIZE * 2 + 1)).map(|index| index * 2).collect();
      assert_eq!(page(&matches, 0), (0, &matches[..PAGE_SIZE], true));
      assert_eq!(
         page(&matches, 1),
         (1, &matches[PAGE_SIZE..PAGE_SIZE * 2], true)
      );
      assert_eq!(page(&matches, 2), (2, &[PAGE_SIZE * 4][..], false));
      assert_eq!(page(&matches, 99), page(&matches, 2));
      assert_eq!(page(&[], 99), (0, &[][..], false));
   }

   #[test]
   fn formats_previews_without_trimming_the_draft_or_splitting_emoji() {
      assert_eq!(preview("  a\nb  ", 20), "  a\nb  ");
      assert_eq!(preview("abc def", 4), "abc …");
      assert_eq!(preview("a😀b", 2), "a…");
      assert_eq!(preview("a😀b", 3), "a😀…");
      assert_eq!(preview("a😀b", 4), "a😀b");
      assert_eq!(unknown(5).1, "Channel unavailable");
      assert_eq!(place("Friends", Some("Chat")), "Friends / Chat");
      assert_eq!(place("Friends", None), "Friends");
   }
}
