//! Pure parts of Polish Wording, tested on the host.

/// Contractions and what they expand to. Fixing a missing apostrophe uses the same list.
pub const CONTRACTIONS: [(&str, &str); 43] = [
   ("wasn't", "was not"),
   ("can't", "cannot"),
   ("don't", "do not"),
   ("won't", "will not"),
   ("isn't", "is not"),
   ("aren't", "are not"),
   ("haven't", "have not"),
   ("hasn't", "has not"),
   ("hadn't", "had not"),
   ("doesn't", "does not"),
   ("didn't", "did not"),
   ("shouldn't", "should not"),
   ("wouldn't", "would not"),
   ("couldn't", "could not"),
   ("that's", "that is"),
   ("what's", "what is"),
   ("there's", "there is"),
   ("how's", "how is"),
   ("where's", "where is"),
   ("when's", "when is"),
   ("who's", "who is"),
   ("why's", "why is"),
   ("you'll", "you will"),
   ("i'll", "I will"),
   ("they'll", "they will"),
   ("it'll", "it will"),
   ("i'm", "I am"),
   ("you're", "you are"),
   ("they're", "they are"),
   ("he's", "he is"),
   ("she's", "she is"),
   ("i've", "I have"),
   ("you've", "you have"),
   ("we've", "we have"),
   ("they've", "they have"),
   ("you'd", "you would"),
   ("he'd", "he would"),
   ("she'd", "she would"),
   ("it'd", "it would"),
   ("we'd", "we would"),
   ("they'd", "they would"),
   ("y'all", "you all"),
   ("here's", "here is"),
];

/// Which fixes to run.
#[derive(Clone, Copy, Default)]
pub struct Fixes {
   pub apostrophes: bool,
   pub expand:      bool,
   pub capitals:    bool,
   pub periods:     bool,
}

const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

fn word_char(c: char) -> bool {
   c.is_ascii_alphanumeric() || c == '_'
}

/// The upper-case pattern of the letters in `word`.
fn caps(word: &str) -> Vec<bool> {
   word.chars().filter(char::is_ascii_alphabetic).map(|c| c.is_ascii_uppercase()).collect()
}

/// `text` with its letters cased like `pattern`; the last flag carries on past its end. The word
/// "I" always stays a capital.
fn recase(text: &str, pattern: &[bool]) -> String {
   let mut index = 0;
   let chars: Vec<char> = text.chars().collect();
   let alone = |k: usize| {
      chars[k] == 'I'
         && (k == 0 || !chars[k - 1].is_ascii_alphabetic())
         && chars.get(k + 1).is_none_or(|n| !n.is_ascii_alphabetic())
   };
   (0..chars.len())
      .map(|k| {
         let c = chars[k];
         if !c.is_ascii_alphabetic() {
            return c;
         }
         let upper = pattern.get(index).copied().unwrap_or(false) || alone(k);
         if index + 1 < pattern.len() {
            index += 1;
         }
         if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }
      })
      .collect()
}

/// Swaps whole words through `lookup`, keeping the case the writer used. Words may hold one
/// inner apostrophe, so both "dont" and "don't" are seen whole.
fn swap_words(text: &str, lookup: impl Fn(&str) -> Option<&'static str>) -> String {
   let mut out = String::with_capacity(text.len());
   let chars: Vec<(usize, char)> = text.char_indices().collect();
   let mut i = 0;
   while i < chars.len() {
      let (start, c) = chars[i];
      let fresh = i == 0 || !word_char(chars[i - 1].1);
      if !word_char(c) || !fresh {
         out.push(c);
         i += 1;
         continue;
      }
      let mut j = i;
      while j < chars.len() && word_char(chars[j].1) {
         j += 1;
      }
      // One inner apostrophe joins two runs: "don" + "'" + "t".
      let mut joined = j;
      if j + 1 < chars.len() && chars[j].1 == '\'' && word_char(chars[j + 1].1) {
         joined = j + 1;
         while joined < chars.len() && word_char(chars[joined].1) {
            joined += 1;
         }
      }
      let end = |k: usize| chars.get(k).map_or(text.len(), |&(at, _)| at);
      let long = &text[start..end(joined)];
      let short = &text[start..end(j)];
      if let Some(found) = (joined > j).then(|| lookup(&long.to_lowercase())).flatten() {
         out.push_str(&recase(found, &caps(long)));
         i = joined;
      } else if let Some(found) = lookup(&short.to_lowercase()) {
         out.push_str(&recase(found, &caps(short)));
         i = j;
      } else {
         out.push_str(long);
         i = joined;
      }
   }
   out
}

/// Adds the apostrophe to contractions typed without one ("dont" becomes "don't").
pub fn apostrophes(text: &str) -> String {
   swap_words(text, |word| {
      if word.contains('\'') {
         return None;
      }
      CONTRACTIONS.iter().find(|(short, _)| short.replace('\'', "") == word).map(|(s, _)| *s)
   })
}

/// Writes contractions out in full ("don't" becomes "do not").
pub fn expand(text: &str) -> String {
   swap_words(text, |word| CONTRACTIONS.iter().find(|(short, _)| *short == word).map(|(_, l)| *l))
}

/// Whether the full stop ending `before` closes a sentence, not an abbreviation or "...".
fn ends_sentence(before: &str) -> bool {
   let mut back = before.chars().rev();
   let Some(mark) = back.next() else {
      return false;
   };
   if mark == '?' || mark == '!' {
      return true;
   }
   if mark != '.' {
      return false;
   }
   let word: String = before[..before.len() - 1]
      .chars()
      .rev()
      .take_while(|c| !c.is_whitespace())
      .collect::<Vec<_>>()
      .into_iter()
      .rev()
      .collect();
   if word.is_empty() || word.ends_with('.') {
      return word.is_empty();
   }
   // "e.g." and "U.S." style, a lone capital ("J."), and "Mr." style.
   let letters: Vec<char> = word.chars().collect();
   if word.contains('.') && letters.len() <= 4 {
      return false;
   }
   if letters.len() == 1 && letters[0].is_ascii_uppercase() {
      return false;
   }
   !(letters.len() == 2 && letters[0].is_ascii_uppercase() && letters[1].is_ascii_lowercase())
}

/// Capitalises the first letter of each sentence and a lone "i", skipping blocked first words
/// and sentences that start with a link.
pub fn capitalise(text: &str, blocked: &[String]) -> String {
   let mut out = String::with_capacity(text.len());
   let mut start = true;
   for (at, c) in text.char_indices() {
      if c == '\n' {
         start = true;
         out.push(c);
         continue;
      }
      if c.is_whitespace() {
         if !start && ends_sentence(&text[..at]) {
            start = true;
         }
         out.push(c);
         continue;
      }
      if start {
         start = false;
         let rest = &text[at..];
         let first: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '\'' || *c == '-' || *c == '_')
            .collect::<String>()
            .to_lowercase();
         let skip = rest.starts_with("http") || (!first.is_empty() && blocked.contains(&first));
         if !skip {
            out.extend(c.to_uppercase());
            continue;
         }
      }
      out.push(c);
   }
   lone_i(&out)
}

/// "i" on its own becomes "I", unless "is" follows (a list item like "i is the index").
fn lone_i(text: &str) -> String {
   let chars: Vec<char> = text.chars().collect();
   let mut out = String::with_capacity(text.len());
   for (k, &c) in chars.iter().enumerate() {
      let before = k == 0 || !word_char(chars[k - 1]);
      let after = chars.get(k + 1).is_none_or(|n| *n == '\'' || n.is_whitespace());
      if c == 'i' && before && after {
         let rest: String = chars[k + 1..].iter().collect();
         let next = rest.trim_start();
         let is_next = rest.starts_with(char::is_whitespace)
            && next.starts_with("is")
            && next[2..].chars().next().is_none_or(|n| !word_char(n));
         if !is_next {
            out.push('I');
            continue;
         }
      }
      out.push(c);
   }
   out
}

/// Ends each line with a full stop when it ends in a letter or digit and not a link.
pub fn periods(text: &str) -> String {
   if text.is_empty() {
      return String::new();
   }
   let lines: Vec<&str> = text.split('\n').collect();
   let mut out: Vec<String> = Vec::with_capacity(lines.len());
   for (k, line) in lines.iter().enumerate() {
      let line = line.trim_end();
      if line.is_empty() {
         if k + 1 < lines.len() {
            out.push(String::new());
         }
         continue;
      }
      let last_word = line.rsplit(char::is_whitespace).next().unwrap_or(line);
      let link = last_word.contains("://") || last_word.starts_with("www.");
      if line.chars().last().is_some_and(|c| c.is_alphanumeric()) && !link {
         out.push(format!("{line}."));
      } else {
         out.push(line.to_owned());
      }
   }
   out.join("\n")
}

/// Hides code spans and blocks behind markers so no fix touches them.
fn hide_code(text: &str) -> (String, Vec<String>) {
   let mut out = String::with_capacity(text.len());
   let mut code = Vec::new();
   let mut rest = text;
   while let Some(at) = rest.find('`') {
      let fence = if rest[at..].starts_with("```") { "```" } else { "`" };
      let body = &rest[at + fence.len()..];
      let Some(close) = body.find(fence) else {
         break;
      };
      out.push_str(&rest[..at]);
      let end = at + fence.len() + close + fence.len();
      out.push(OPEN);
      out.push_str(&code.len().to_string());
      out.push(CLOSE);
      code.push(rest[at..end].to_owned());
      rest = &rest[end..];
   }
   out.push_str(rest);
   (out, code)
}

fn show_code(text: &str, code: &[String]) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(at) = rest.find(OPEN) {
      out.push_str(&rest[..at]);
      let after = &rest[at + OPEN.len_utf8()..];
      let Some(close) = after.find(CLOSE) else {
         out.push_str(&rest[at..]);
         return out;
      };
      match after[..close].parse::<usize>().ok().and_then(|n| code.get(n)) {
         Some(block) => out.push_str(block),
         None => out.push_str(&rest[at..at + OPEN.len_utf8() + close + CLOSE.len_utf8()]),
      }
      rest = &after[close + CLOSE.len_utf8()..];
   }
   out.push_str(rest);
   out
}

/// Runs the chosen fixes over a message, leaving code alone.
pub fn polish(text: &str, fixes: Fixes, blocked: &[String]) -> String {
   let (mut work, code) = hide_code(text);
   if fixes.apostrophes || fixes.expand {
      work = apostrophes(&work);
   }
   if fixes.capitals {
      work = capitalise(&work, blocked);
   }
   if fixes.periods {
      work = periods(&work);
   }
   if fixes.expand {
      work = expand(&work);
   }
   show_code(&work, &code)
}

/// The blocked words setting as a lower-case list.
pub fn blocked_words(raw: &str) -> Vec<String> {
   raw.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// A random-looking number from a seed.
pub fn roll(seed: u64) -> u64 {
   let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
   x ^= x << 13;
   x ^= x >> 7;
   x ^= x << 17;
   x
}

/// Whether this send is one of the `chance` percent that get full stops.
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

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn adds_apostrophes() {
      assert_eq!(apostrophes("I dont know, IM sure"), "I don't know, I'M sure");
      assert_eq!(apostrophes("Cant stop, wont stop"), "Can't stop, won't stop");
      assert_eq!(apostrophes("don't touch donts"), "don't touch donts");
   }

   #[test]
   fn expands() {
      assert_eq!(expand("Don't go, it's fine, y'all"), "Do not go, it's fine, you all");
      assert_eq!(expand("i'm here"), "I am here");
   }

   #[test]
   fn capitals() {
      let blocked = blocked_words("ok, lol");
      let sentences = capitalise("hello there. how are you? fine", &[]);
      assert_eq!(sentences, "Hello there. How are you? Fine");
      assert_eq!(capitalise("wait... what", &[]), "Wait... what");
      assert_eq!(capitalise("see e.g. this", &[]), "See e.g. this");
      assert_eq!(capitalise("ok sure\nlol yes\nnew line", &blocked), "ok sure\nlol yes\nNew line");
      assert_eq!(capitalise("https://x.test is it", &[]), "https://x.test is it");
      let lone = capitalise("so i think i'm right, i is one", &[]);
      assert_eq!(lone, "So I think I'm right, i is one");
   }

   #[test]
   fn full_stops() {
      assert_eq!(periods("one\ntwo!\n\nsee https://x.test\n"), "one.\ntwo!\n\nsee https://x.test");
   }

   #[test]
   fn code_is_left_alone() {
      let all = Fixes {
         apostrophes: true,
         expand:      false,
         capitals:    true,
         periods:     true,
      };
      assert_eq!(polish("dont run `dont x` now", all, &[]), "Don't run `dont x` now.");
      assert_eq!(polish("```\ncant\n``` ok", all, &[]), "```\ncant\n``` ok.");
   }
}
