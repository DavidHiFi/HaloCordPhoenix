//! OpSec's checks and text steps that need no regex engine.

/// Accent fixes run before the Italian tables.
pub const IT_ACCENTS: &[(&str, &str, &str)] = &[
   (r"\bperche\b", "gi", "perché"),
   (r"\bcioe\b", "gi", "cioè"),
   (r"\bpo\b", "gi", "po'"),
   (r"\bil di (\d+)", "gi", "il dì $1"),
];

const SLANG: &[&str] = &[
   "lol", "lmao", "rofl", "wth", "wtf", "idk", "imo", "ngl", "tbh", "smh", "hbu", "hru", "srsly", "fr", "frfr", "yo",
   "yall", "ya", "nvm", "omg", "jk", "lmk", "ily", "ily2k", "brb", "gtg", "afk", "ikr", "wbu", "bff", "ffs", "ftw",
   "ftb", "ppl", "str8", "cul8r", "gr8", "2day", "2moro", "2nite", "b4", "l8r", "c ya", "noob", "n00b", "newb", "hax",
   "haxor", "skr", "dw", "irl", "asap", "fyi", "boh", "va bè", "vabbè", "abbasta", "niente", "ninte", "dai", "andiamo",
   "stai", "basta", "figo", "forte", "cazzo", "merda", "porco", "madonna", "daiii", "mah", "eh", "oh", "ah",
];

const ITALIAN: &[&[&str]] = &[
   &["ciao", "buongiorno", "buonasera", "buonanotte", "grazie", "prego", "per favore", "per piacere"],
   &["perché", "perche", "come", "dove", "quale", "quanto", "quando"],
   &["sono", "hai", "ha", "abbiamo", "avete", "hanno", "è", "e", "o", "ma", "se", "che"],
   &["io", "tu", "lui", "lei", "noi", "voi", "loro"],
   &["mio", "tuo", "suo", "nostro", "vostro", "loro"],
   &["questo", "quello", "questa", "quella", "questi", "quei", "quelle"],
   &["nel", "nella", "nei", "nelle", "allo", "alla", "ai", "alle"],
   &["di", "da", "in", "con", "su", "per", "tra", "fra"],
   &["non", "no", "sì", "si", "ne", "ci", "vi", "mi", "ti"],
   &["più", "meno", "molto", "poco", "tanto", "troppo", "abbastanza"],
   &["faccio", "fatto", "andato", "venuto", "detto", "preso", "messo"],
   &["bene", "male", "bravo", "bello", "brutto", "grande", "piccolo"],
   &["ragazzo", "ragazza", "amico", "amica", "casa", "lavoro", "scuola"],
   &["giorno", "notte", "mattina", "pomeriggio", "sera", "settimana", "mese", "anno"],
];

/// First of the private-use characters that stand in for protected pieces.
const MASK: u32 = 0xE000;
const MASK_END: u32 = 0xF8FF;

fn words(text: &str) -> Vec<String> {
   text
      .to_lowercase()
      .split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
      .filter(|word| !word.is_empty())
      .map(str::to_owned)
      .collect()
}

fn has_phrase(words: &[String], phrase: &str) -> bool {
   let parts: Vec<&str> = phrase.split(' ').collect();
   words.windows(parts.len()).any(|window| window.iter().zip(&parts).all(|(word, part)| word == part))
}

/// True when other scripts outweigh Latin letters, as the original's 50% test.
#[must_use]
pub fn is_english(text: &str) -> bool {
   let latin = text.chars().filter(char::is_ascii_alphabetic).count();
   let total = text
      .chars()
      .filter(|&letter| {
         letter.is_ascii_alphabetic()
            || matches!(letter as u32, 0x0400..=0x04FF | 0x0600..=0x06FF | 0x4E00..=0x9FFF | 0x3040..=0x30FF)
      })
      .count();
   #[expect(clippy::cast_precision_loss, reason = "message lengths are far below 2^52")]
   let ratio = latin as f64 / total.max(1) as f64;
   total == 0 || ratio > 0.5
}

/// Two or more groups of common Italian words, or one group and an accented vowel.
#[must_use]
pub fn is_italian(text: &str) -> bool {
   let words = words(text);
   let groups = ITALIAN.iter().filter(|group| group.iter().any(|phrase| has_phrase(&words, phrase))).count();
   let accent = usize::from(text.chars().any(|letter| "àèìòùÀÈÌÒÙ".contains(letter)));
   groups + accent >= 2
}

/// More than 15% of the words are chat slang, so spelling fixes stay off.
#[must_use]
pub fn is_slang(text: &str) -> bool {
   let words = words(text);
   let hits = SLANG.iter().filter(|slang| has_phrase(&words, slang)).count();
   let total = text.split_whitespace().count().max(1);
   #[expect(clippy::cast_precision_loss, reason = "message lengths are far below 2^52")]
   let ratio = hits as f64 / total as f64;
   ratio > 0.15
}

/// Shouting: more than three letters and none of them lower case.
#[must_use]
pub fn is_all_caps(text: &str) -> bool {
   let letters: Vec<char> = text.chars().filter(char::is_ascii_alphabetic).collect();
   letters.len() > 3 && letters.iter().all(char::is_ascii_uppercase)
}

/// Shouted text back to normal case, first letter kept up.
#[must_use]
pub fn calm_caps(text: &str) -> String {
   let mut chars = text.chars();
   chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars.as_str().to_lowercase().chars()).collect())
}

const fn is_word(byte: u8) -> bool {
   byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Bytes of the code, link, mention or emoji that starts `rest`, if one does.
fn protected(rest: &str) -> Option<usize> {
   let bytes = rest.as_bytes();
   if let Some(body) = rest.strip_prefix("```") {
      return body.find("```").map(|end| end + 6);
   }
   if let Some(body) = rest.strip_prefix('`') {
      return body.find(['`', '\n']).filter(|&end| body.as_bytes()[end] == b'`').map(|end| end + 2);
   }
   if rest.starts_with("https://") || rest.starts_with("http://") {
      let scheme = rest.find("//").unwrap_or(0) + 2;
      let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
      return (end > scheme).then_some(end);
   }
   if rest.starts_with('<') {
      let end = rest.find(|letter: char| letter == '>' || letter.is_whitespace())?;
      let inner = &rest[1..end];
      let tagged = inner.starts_with(['@', '#', ':', 't', 'a', '/']) && inner.contains(|letter: char| letter.is_ascii_digit());
      return (bytes.get(end) == Some(&b'>') && tagged).then_some(end + 1);
   }
   if let Some(body) = rest.strip_prefix(':') {
      let name = body.bytes().take_while(|&byte| is_word(byte)).count();
      return (name > 0 && body.as_bytes().get(name) == Some(&b':')).then_some(name + 2);
   }
   None
}

/// The text with each protected piece swapped for one private-use character,
/// and the pieces in order. `None` when the text already holds such characters.
#[must_use]
pub fn protect(text: &str) -> Option<(String, Vec<String>)> {
   if text.chars().any(|letter| (MASK..=MASK_END).contains(&(letter as u32))) {
      return None;
   }
   let mut masked = String::with_capacity(text.len());
   let mut saved = Vec::new();
   let mut at = 0;
   while at < text.len() {
      let rest = &text[at..];
      let starts = at == 0 || !is_word(text.as_bytes()[at - 1]);
      if let Some(len) = protected(rest).filter(|_| starts || !rest.starts_with(':')) {
         let index = u32::try_from(saved.len()).ok()?;
         masked.push(char::from_u32(MASK + index).filter(|letter| (*letter as u32) <= MASK_END)?);
         saved.push(rest[..len].to_owned());
         at += len;
         continue;
      }
      let letter = rest.chars().next()?;
      masked.push(letter);
      at += letter.len_utf8();
   }
   Some((masked, saved))
}

/// Puts the protected pieces back.
#[must_use]
pub fn restore(masked: &str, saved: &[String]) -> String {
   let mut out = String::with_capacity(masked.len() + saved.iter().map(String::len).sum::<usize>());
   for letter in masked.chars() {
      let index = (letter as u32).wrapping_sub(MASK) as usize;
      match saved.get(index).filter(|_| (MASK..=MASK_END).contains(&(letter as u32))) {
         Some(piece) => out.push_str(piece),
         None => out.push(letter),
      }
   }
   out
}

fn is_mask(letter: char) -> bool {
   (MASK..=MASK_END).contains(&(letter as u32))
}

/// Runs of spaces become one, and spaces at the start and end of each line go.
#[must_use]
pub fn fix_spaces(text: &str) -> String {
   text
      .split('\n')
      .map(|line| {
         let mut out = String::with_capacity(line.len());
         for letter in line.trim_matches(' ').chars() {
            if !(letter == ' ' && out.ends_with(' ')) {
               out.push(letter);
            }
         }
         out
      })
      .collect::<Vec<_>>()
      .join("\n")
}

/// A capital for the first letter of the text and of each sentence after `.`, `!` or `?`.
#[must_use]
pub fn capitalise(text: &str) -> String {
   let chars: Vec<char> = text.chars().collect();
   let mut out = chars.clone();
   if chars.first().is_some_and(char::is_ascii_lowercase) {
      out[0] = chars[0].to_ascii_uppercase();
   }
   for (at, letter) in chars.iter().enumerate() {
      if !matches!(letter, '.' | '!' | '?') {
         continue;
      }
      let gap = chars[at + 1..].iter().take_while(|next| next.is_whitespace()).count();
      if gap > 0 && chars.get(at + 1 + gap).is_some_and(char::is_ascii_lowercase) {
         out[at + 1 + gap] = chars[at + 1 + gap].to_ascii_uppercase();
      }
   }
   out.into_iter().collect()
}

/// A full stop after a last word, number or closing bracket or quote. Code,
/// links, emoji and text that already ends in punctuation stay as they are.
#[must_use]
pub fn add_period(text: &str) -> String {
   let body = text.trim_end();
   let Some(last) = body.chars().last() else {
      return text.to_owned();
   };
   if is_mask(last) || !(last.is_alphanumeric() || ")]\"'’”".contains(last)) {
      return text.to_owned();
   }
   format!("{body}.{}", &text[body.len()..])
}

/// Straight quotes to curly: one after a space, a bracket or the start opens,
/// any other closes, so apostrophes become ’.
#[must_use]
pub fn curly_quotes(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 8);
   let mut before: Option<char> = None;
   for letter in text.chars() {
      let opens = before.is_none_or(|prev| prev.is_whitespace() || "([{“‘".contains(prev));
      let swap = match (letter, opens) {
         ('\'', true) => '‘',
         ('\'', false) => '’',
         ('"', true) => '“',
         ('"', false) => '”',
         _ => letter,
      };
      out.push(swap);
      before = Some(letter);
   }
   out
}

/// A regex that finds `text` literally.
#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 4);
   for letter in text.chars() {
      if "\\^$.*+?()[]{}|/".contains(letter) {
         out.push('\\');
      }
      out.push(letter);
   }
   out
}

/// Each `word=replacement` line as a whole-word, any-case regex source and a
/// replacement with `$` kept literal.
#[must_use]
pub fn custom_rules(text: &str) -> Vec<(String, String)> {
   text
      .lines()
      .filter_map(|line| {
         let (word, swap) = line.split_once('=')?;
         let (word, swap) = (word.trim(), swap.trim());
         if word.is_empty() || swap.is_empty() {
            return None;
         }
         let edge = |letter: Option<char>| if letter.is_some_and(|letter| letter.is_ascii_alphanumeric() || letter == '_') { r"\b" } else { "" };
         let source = format!("{}{}{}", edge(word.chars().next()), escape(word), edge(word.chars().last()));
         Some((source, swap.replace('$', "$$")))
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn spots_languages() {
      assert!(is_english("hello there"));
      assert!(is_english("123 !!"));
      assert!(!is_english("привет как дела ok"));
      assert!(is_italian("ciao, come stai?"));
      assert!(is_italian("perché è così"));
      assert!(!is_italian("hello there friend"));
   }

   #[test]
   fn spots_slang_and_shouting() {
      assert!(is_slang("lol idk"));
      assert!(!is_slang("I will be there in a few minutes, see you soon friend"));
      assert!(is_all_caps("STOP THAT"));
      assert!(!is_all_caps("OK"));
      assert!(!is_all_caps("Stop that"));
      assert_eq!(calm_caps("STOP THAT NOW"), "Stop that now");
   }

   #[test]
   fn protects_and_restores() {
      let text = "see `the code` and https://a.b/c <@123> <:x:45> :smile: ```\nim\n``` ok";
      let (masked, saved) = protect(text).unwrap();
      assert_eq!(saved.len(), 6);
      assert!(masked.starts_with("see "));
      assert!(!masked.contains("im"));
      assert_eq!(restore(&masked, &saved), text);
      assert!(protect("a 10:30:00 b").unwrap().1.is_empty());
      assert!(protect("x\u{E000}").is_none());
   }

   #[test]
   fn tidies_spaces_and_capitals() {
      assert_eq!(fix_spaces("  a   b  \n c "), "a b\nc");
      assert_eq!(capitalise("hi. how are you?  good! ok"), "Hi. How are you?  Good! Ok");
      assert_eq!(capitalise("e.g. this"), "E.g. This");
   }

   #[test]
   fn adds_a_full_stop_only_where_it_fits() {
      assert_eq!(add_period("hello"), "hello.");
      assert_eq!(add_period("hello \n"), "hello. \n");
      assert_eq!(add_period("hello!"), "hello!");
      assert_eq!(add_period("look:"), "look:");
      assert_eq!(add_period("(see)"), "(see).");
      assert_eq!(add_period("code \u{E000}"), "code \u{E000}");
      assert_eq!(add_period(""), "");
   }

   #[test]
   fn curls_quotes() {
      assert_eq!(curly_quotes("he said \"don't\" ('ok')"), "he said “don’t” (‘ok’)");
   }

   #[test]
   fn reads_custom_rules() {
      let rules = custom_rules("brb=be right back\nbad\n a.b = $5 \n:)=smile\n=x");
      assert_eq!(rules, vec![
         (r"\bbrb\b".to_owned(), "be right back".to_owned()),
         (r"\ba\.b\b".to_owned(), "$$5".to_owned()),
         (r":\)".to_owned(), "smile".to_owned()),
      ]);
   }
}
