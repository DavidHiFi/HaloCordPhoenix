//! Pure parts of Ingtoninator, tested on the host.

/// Byte ranges of the words that may get the suffix: runs of letters outside links, `<...>`
/// tokens (mentions, custom emojis, timestamps) and code.
pub fn words(text: &str) -> Vec<(usize, usize)> {
   let mut out = Vec::new();
   let mut blocked = vec![false; text.len()];
   let mut block = |start: usize, end: usize| {
      for flag in &mut blocked[start..end.min(text.len())] {
         *flag = true;
      }
   };
   for scheme in ["https://", "http://"] {
      let mut from = 0;
      while let Some(at) = text[from..].find(scheme) {
         let start = from + at;
         let end = text[start..].find(char::is_whitespace).map_or(text.len(), |n| start + n);
         block(start, end);
         from = end;
      }
   }
   for (open, close) in [("<", ">"), ("```", "```"), ("`", "`")] {
      let mut from = 0;
      while let Some(at) = text[from..].find(open) {
         let start = from + at;
         let Some(len) = text[start + open.len()..].find(close) else {
            break;
         };
         let end = start + open.len() + len + close.len();
         block(start, end);
         from = end;
      }
   }
   let mut start = None;
   for (index, ch) in text.char_indices().chain([(text.len(), ' ')]) {
      match (ch.is_alphabetic() && !blocked[index.min(text.len() - 1)], start) {
         (true, None) => start = Some(index),
         (false, Some(begin)) => {
            out.push((begin, index));
            start = None;
         },
         _ => {},
      }
   }
   out
}

/// Words Vencord's plugin leaves alone: "I", and words ending in a, e, o, u or y.
pub fn legal(word: &str) -> bool {
   if word.eq_ignore_ascii_case("i") {
      return false;
   }
   let last = word.chars().last().map(|c| c.to_ascii_lowercase());
   !matches!(last, Some('a' | 'e' | 'o' | 'u' | 'y') | None)
}

/// What to add to an upper-cased word so it ends in INGTON.
pub fn suffix(upper: &str) -> &'static str {
   const STEPS: [(&str, &str); 6] = [
      ("INGTON", ""),
      ("INGTO", "N"),
      ("INGT", "ON"),
      ("ING", "TON"),
      ("IN", "GTON"),
      ("I", "NGTON"),
   ];
   STEPS
      .iter()
      .find(|(end, _)| upper.ends_with(end))
      .map_or("INGTON", |(_, add)| add)
}

/// `text` with "ington" after one legal word, picked by `roll`, or none when no word fits.
pub fn ingtonate(text: &str, roll: u64) -> Option<String> {
   let legal: Vec<(usize, usize)> =
      words(text).into_iter().filter(|&(s, e)| legal(&text[s..e])).collect();
   if legal.is_empty() {
      return None;
   }
   let pick = usize::try_from(roll % legal.len() as u64).ok()?;
   let (start, end) = legal[pick];
   let word = &text[start..end];
   let upper = word.to_uppercase();
   let mut add = suffix(&upper).to_owned();
   if word != upper {
      add = add.to_lowercase();
   }
   if add.is_empty() {
      return None;
   }
   Some(format!("{}{add}{}", &text[..end], &text[end..]))
}

/// A cheap scramble of the clock, enough to pick a word.
pub fn roll(seed: u64) -> u64 {
   let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
   x ^= x << 13;
   x ^= x >> 7;
   x ^= x << 17;
   x
}

/// Whether this send is one of the `chance` percent that get changed.
pub fn lucky(time: u64, chance: f64) -> bool {
   if chance >= 100.0 {
      return true;
   }
   if chance <= 0.0 || chance.is_nan() {
      return false;
   }
   #[expect(clippy::cast_precision_loss, reason = "under 10000")]
   let pick = (roll(time.rotate_left(17)) % 10_000) as f64;
   pick < chance * 100.0
}

/// A slash command name Discord accepts, from what was typed in the setting.
pub fn command_name(raw: &str) -> Option<String> {
   let name = raw.trim().trim_start_matches('/').to_lowercase();
   let ok = (1..=32).contains(&name.chars().count())
      && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
   ok.then_some(name)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn suffixes() {
      assert_eq!(suffix("WASH"), "INGTON");
      assert_eq!(suffix("BRING"), "TON");
      assert_eq!(suffix("WASHINGTON"), "");
      assert_eq!(suffix("PIN"), "GTON");
   }

   #[test]
   fn adds_to_the_picked_word() {
      assert_eq!(ingtonate("wash it", 0).as_deref(), Some("washington it"));
      assert_eq!(ingtonate("wash it", 1).as_deref(), Some("wash itington"));
      assert_eq!(ingtonate("LOUD", 0).as_deref(), Some("LOUDINGTON"));
   }

   #[test]
   fn skips_illegal_words_links_mentions_and_code() {
      assert_eq!(ingtonate("I see you", 0), None);
      assert_eq!(ingtonate("https://example.com/path", 0), None);
      assert_eq!(ingtonate("<@123> <:cat:456> `code`", 0), None);
      assert_eq!(ingtonate("see https://x.com/walk dog", 0).as_deref(), Some("see https://x.com/walk dogington"));
   }

   #[test]
   fn handles_non_ascii() {
      assert_eq!(ingtonate("café ñam", 0).as_deref(), Some("caféington ñam"));
   }

   #[test]
   fn chance_and_command_name() {
      assert!(lucky(5, 100.0));
      assert!(!lucky(5, 0.0));
      let hits = (0..1000u64).filter(|t| lucky(*t * 7919, 50.0)).count();
      assert!((350..650).contains(&hits), "{hits}");
      assert_eq!(command_name(" /Ington ").as_deref(), Some("ington"));
      assert_eq!(command_name("two words"), None);
   }
}
