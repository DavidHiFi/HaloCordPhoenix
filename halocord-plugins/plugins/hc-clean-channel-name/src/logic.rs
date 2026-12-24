//! Cleaning a channel name, as Equicord's CleanChannelName does: fullwidth
//! and small-caps letters back to plain ones, emoji and decoration out,
//! pipes and odd characters become the separator (a space for voice and
//! category channels, a dash elsewhere), dashes collapsed. Rust has no
//! NFKC or emoji property tables, so those two steps cover the common
//! ranges by hand.

use std::collections::BTreeMap;

/// Small-caps letters and what they stand for, as the original maps them.
const SMALL_CAPS: &[(char, char)] = &[
   ('ᴀ', 'a'), ('ʙ', 'b'), ('ᴄ', 'c'), ('ᴅ', 'd'), ('ᴇ', 'e'), ('ꜰ', 'f'), ('ɢ', 'g'), ('ʜ', 'h'),
   ('ɪ', 'i'), ('ᴊ', 'j'), ('ᴋ', 'k'), ('ʟ', 'l'), ('ᴍ', 'm'), ('ɴ', 'n'), ('ᴏ', 'o'), ('ᴘ', 'p'),
   ('ǫ', 'q'), ('ʀ', 'r'), ('ꜱ', 's'), ('ᴛ', 't'), ('ᴜ', 'u'), ('ᴠ', 'v'), ('ᴡ', 'w'), ('x', 'x'),
   ('ʏ', 'y'), ('ᴢ', 'z'),
];

fn folds(letter: char) -> Vec<char> {
   let code = letter as u32;
   match letter {
      'ﬀ' => vec!['f', 'f'],
      'ﬁ' => vec!['f', 'i'],
      'ﬂ' => vec!['f', 'l'],
      'ﬃ' => vec!['f', 'f', 'i'],
      'ﬄ' => vec!['f', 'f', 'l'],
      'ﬅ' | 'ﬆ' => vec!['s', 't'],
      _ if (0xFF01..=0xFF5E).contains(&code) => vec![char::from_u32(code - 0xFEE0).unwrap_or(letter)],
      _ => match SMALL_CAPS.iter().find(|(small, _)| *small == letter) {
         Some((_, plain)) => vec![*plain],
         None => vec![letter],
      },
   }
}

/// Whether a character is a picture emoji (the common ranges of the
/// Unicode Extended_Pictographic property), a joiner, or a skin tone.
fn pictographic(letter: char) -> bool {
   let code = letter as u32;
   matches!(code,
      0x1F000..=0x1FAFF
      | 0x2600..=0x27BF
      | 0x2300..=0x23FF
      | 0x2B00..=0x2BFF
      | 0x203C | 0x2049 | 0x2122 | 0x2139
      | 0x2194..=0x21AA
      | 0x25AA | 0x25AB | 0x25B6 | 0x25C0 | 0x25FB..=0x25FE
      | 0x2934 | 0x2935
      | 0x3030 | 0x303D | 0x3297 | 0x3299
      | 0xFE0F | 0x200D)
}

fn printable(letter: char) -> bool {
   (' '..='~').contains(&letter)
}

/// The cleaned form of a channel name of the given Discord type, or the
/// name itself when cleaning leaves nothing.
#[must_use]
pub fn compute_clean(name: &str, kind: u64) -> String {
   if name.is_empty() {
      return String::new();
   }
   let separator = if matches!(kind, 2 | 4) { ' ' } else { '-' };
   let folded: Vec<char> = name.chars().flat_map(folds).collect();
   // Emoji out, with one non-printable neighbour each side, as the
   // original's pattern takes.
   let mut drop = vec![false; folded.len()];
   for (at, &letter) in folded.iter().enumerate() {
      if pictographic(letter) {
         drop[at] = true;
         if at > 0 && !printable(folded[at - 1]) {
            drop[at - 1] = true;
         }
         if let Some(next) = folded.get(at + 1)
            && !printable(*next)
         {
            drop[at + 1] = true;
         }
      }
   }
   let kept: Vec<char> = folded.into_iter().zip(drop).filter(|(_, gone)| !gone).map(|(letter, _)| letter).collect();
   // Pipes become the separator, eating one dash each side.
   let mut piped: Vec<char> = Vec::new();
   let mut at = 0;
   while at < kept.len() {
      if kept[at] == '|' {
         if piped.last() == Some(&'-') {
            piped.pop();
         }
         piped.push(separator);
         at += 1;
         if kept.get(at) == Some(&'-') {
            at += 1;
         }
      } else {
         piped.push(kept[at]);
         at += 1;
      }
   }
   // Anything not a letter and not plain printable ASCII becomes the
   // separator, eating one dash each side.
   let mut staged: Vec<char> = Vec::new();
   let mut at = 0;
   while at < piped.len() {
      let letter = piped[at];
      if letter.is_alphabetic() || printable(letter) {
         staged.push(letter);
         at += 1;
      } else {
         if staged.last() == Some(&'-') {
            staged.pop();
         }
         staged.push(separator);
         at += 1;
         if piped.get(at) == Some(&'-') {
            at += 1;
         }
      }
   }
   // Dashes collapse to one, and one leading or trailing dash goes.
   let mut out: Vec<char> = Vec::new();
   for letter in staged {
      if letter == '-' && out.last() == Some(&'-') {
         continue;
      }
      out.push(letter);
   }
   if out.first() == Some(&'-') {
      out.remove(0);
   }
   if out.last() == Some(&'-') {
      out.pop();
   }
   let cleaned: String = out.into_iter().collect();
   if cleaned.is_empty() { name.to_owned() } else { cleaned }
}

/// The ignored channel ids in a setting value: comma separated, trimmed.
#[must_use]
pub fn ignored(text: &str) -> Vec<u64> {
   text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

/// The ignored list with `id` added or removed, as setting text.
#[must_use]
pub fn toggled(text: &str, id: u64) -> String {
   let mut list = ignored(text);
   if list.contains(&id) {
      list.retain(|held| *held != id);
   } else {
      list.push(id);
   }
   list.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

/// What each known channel should show (original name, type) cleaned,
/// skipping ignored channels and names that do not change.
#[must_use]
pub fn wanted(
   channels: &BTreeMap<u64, (String, u64)>,
   ignored: &[u64],
) -> BTreeMap<u64, String> {
   channels
      .iter()
      .filter(|(id, _)| !ignored.contains(id))
      .filter_map(|(id, (name, kind))| {
         let clean = compute_clean(name, *kind);
         (clean != *name).then_some((*id, clean))
      })
      .collect()
}

/// The renames to make and the channels to put back, going from what is
/// shown now to what should show.
#[must_use]
pub fn diff(
   shown: &BTreeMap<u64, String>,
   wanted: &BTreeMap<u64, String>,
) -> (Vec<(u64, String)>, Vec<u64>) {
   let show = wanted
      .iter()
      .filter(|(id, name)| shown.get(*id) != Some(*name))
      .map(|(id, name)| (*id, name.clone()))
      .collect();
   let reset = shown.keys().filter(|id| !wanted.contains_key(id)).copied().collect();
   (show, reset)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn cleaning() {
      assert_eq!(compute_clean("🎉┃announcements🎉", 0), "announcements");
      assert_eq!(compute_clean("ᴀɴɴᴏᴜɴᴄᴇᴍᴇɴᴛs", 0), "announcements");
      assert_eq!(compute_clean("ｔｅｓｔ", 0), "test");
      assert_eq!(compute_clean("general | chat", 2), "general   chat");
      assert_eq!(compute_clean("a--b", 0), "a-b");
      assert_eq!(compute_clean("-a-", 0), "a");
      assert_eq!(compute_clean("plain-name_1", 0), "plain-name_1");
      assert_eq!(compute_clean("🎉", 0), "🎉");
      assert_eq!(compute_clean("", 0), "");
      assert_eq!(compute_clean("日本語", 0), "日本語");
   }

   #[test]
   fn lists() {
      assert_eq!(ignored("3, 7,x,9"), [3, 7, 9]);
      assert_eq!(toggled("3,7", 7), "3");
      assert_eq!(toggled("3", 7), "3,7");
      assert_eq!(toggled("", 7), "7");
   }

   #[test]
   fn plans() {
      let channels = BTreeMap::from([
         (1u64, ("🎉party".to_owned(), 0u64)),
         (2u64, ("plain".to_owned(), 0u64)),
         (3u64, ("🎉skip".to_owned(), 0u64)),
      ]);
      let want = wanted(&channels, &[3]);
      assert_eq!(want.len(), 1);
      assert_eq!(want.get(&1).map(String::as_str), Some("party"));
      let shown = BTreeMap::from([(1u64, "old".to_owned()), (9u64, "gone".to_owned())]);
      let (show, reset) = diff(&shown, &want);
      assert_eq!(show, [(1, "party".to_owned())]);
      assert_eq!(reset, [9]);
   }
}
