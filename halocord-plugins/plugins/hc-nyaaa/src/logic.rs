//! Turns text into cute nya speak: word swaps, soft sounds, faces and tildes.

/// Discord's message limit, counted the way Discord counts it.
const LIMIT: usize = 2000;

const WORDS: &[(&str, &str)] = &[
   ("hello", "hewwo"),
   ("hi", "hii"),
   ("hey", "heyy"),
   ("yes", "nyes"),
   ("yeah", "nyeah"),
   ("yep", "nyep"),
   ("yup", "nyup"),
   ("no", "nyoo"),
   ("nope", "nyope"),
   ("nah", "nyah"),
   ("you", "nyu"),
   ("your", "nyur"),
   ("yours", "nyurs"),
   ("you're", "nyure"),
   ("youre", "nyure"),
   ("love", "wuv"),
   ("loves", "wuvs"),
   ("loved", "wuvved"),
   ("like", "wike"),
   ("likes", "wikes"),
   ("liked", "wiked"),
   ("cute", "kawaii"),
   ("cat", "neko"),
   ("cats", "nekos"),
   ("dog", "doggo"),
   ("dogs", "doggos"),
   ("friend", "fwiend"),
   ("friends", "fwiends"),
   ("small", "smol"),
   ("watch", "nyatch"),
   ("watching", "nyatchin"),
   ("watched", "nyatched"),
   ("watches", "nyatches"),
   ("eat", "nom"),
   ("food", "nummies"),
   ("play", "pway"),
   ("playing", "pwayin"),
   ("please", "pwease"),
   ("sorry", "sowwy"),
   ("thanks", "thankies"),
   ("thank", "fank"),
   ("what", "wat"),
   ("this", "dis"),
   ("that", "dat"),
   ("the", "da"),
   ("they", "dey"),
   ("them", "dem"),
   ("their", "deir"),
   ("with", "wif"),
   ("without", "wifout"),
   ("for", "fur"),
   ("have", "hab"),
   ("my", "mya"),
   ("me", "mew"),
   ("good", "gud"),
   ("morning", "mornin"),
   ("night", "nyight"),
   ("stop", "stawp"),
   ("stupid", "baka"),
   ("idiot", "baka"),
   ("really", "weally"),
   ("little", "wittle"),
   ("ok", "oki"),
   ("okay", "oki"),
   ("bye", "baii"),
   ("lol", "hehe"),
];

pub const FACES: &[&str] = &[
   "(>~<)",
   "(>ω<)",
   "(≧◡≦)",
   "(˶ᵔᵕᵔ˶)",
   "૮₍ ˶•⤙•˶ ₎ა",
   "(=^･ω･^=)",
   "(,,ฅωฅ,,)",
   "( •̀ ω •́ )",
   "(⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)",
   "(,,>﹏<,,)",
   "UwU",
   "OwO",
   "nya~",
   "(ᵔᴥᵔ)",
];

const HONORIFICS: &[&str] = &["chan", "kun", "sama", "senpai", "san", "tan", "chin"];

const CUTE_NAMES: &[&str] = &[
   "Yuki", "Mochi", "Hana", "Sakura", "Kiki", "Mimi", "Momo", "Chibi", "Suki", "Rin", "Yuna", "Koko", "Pocky",
   "Neko", "Aiko", "Hoshi",
];

/// A small seeded random source, so the same seed gives the same text in tests.
pub struct Rng(u64);

impl Rng {
   #[must_use]
   pub fn new(seed: u64) -> Self {
      Self(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
   }

   fn next(&mut self) -> u64 {
      self.0 ^= self.0 << 13;
      self.0 ^= self.0 >> 7;
      self.0 ^= self.0 << 17;
      self.0
   }

   /// A whole number below `n`.
   #[expect(clippy::cast_possible_truncation, reason = "the result is below n, which is a usize")]
   fn below(&mut self, n: usize) -> usize {
      (self.next() % n as u64) as usize
   }

   /// True `percent` times out of a hundred.
   fn chance(&mut self, percent: u64) -> bool {
      self.next() % 100 < percent
   }

   fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
      list[self.below(list.len())]
   }
}

/// What to add on top of the word swaps.
#[derive(Clone, Copy, Debug)]
pub struct Style {
   pub faces:   bool,
   pub tildes:  bool,
   pub stutter: bool,
}

fn units(text: &str) -> usize {
   text.encode_utf16().count()
}

fn is_word(byte: u8) -> bool {
   byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The length of a protected piece starting at `rest`: code, a link, a mention, a custom
/// emoji, a timestamp or an `:emoji:`. These pass through untouched.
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
   if rest.starts_with("<@") || rest.starts_with("<#") {
      let body = &rest[2..];
      let end = body.find(|c: char| c == '<' || c == '>' || c.is_whitespace())?;
      return (body.as_bytes()[end] == b'>').then_some(end + 3);
   }
   if let Some(stamp) = rest.strip_prefix("<t:") {
      let digits = stamp.bytes().take_while(u8::is_ascii_digit).count();
      if digits == 0 {
         return None;
      }
      let after = &rest[3 + digits..];
      let end = after.find(['<', '>'])?;
      return (after.as_bytes()[end] == b'>').then_some(3 + digits + end + 1);
   }
   if rest.starts_with("<:") || rest.starts_with("<a:") {
      let start = if bytes[1] == b'a' { 3 } else { 2 };
      let name = rest[start..].bytes().take_while(|&b| is_word(b)).count();
      let colon = start + name;
      if name == 0 || bytes.get(colon) != Some(&b':') {
         return None;
      }
      let digits = rest[colon + 1..].bytes().take_while(u8::is_ascii_digit).count();
      let close = colon + 1 + digits;
      return (digits > 0 && bytes.get(close) == Some(&b'>')).then_some(close + 1);
   }
   if let Some(body) = rest.strip_prefix(':') {
      let name = body.bytes().take_while(|&b| is_word(b)).count();
      return (name > 0 && body.as_bytes().get(name) == Some(&b':')).then_some(name + 2);
   }
   None
}

fn keep_case(original: &str, swap: &str) -> String {
   let upper = original.to_uppercase();
   if original.len() > 1 && original == upper {
      return swap.to_uppercase();
   }
   if original.starts_with(|c: char| c.is_ascii_uppercase()) {
      let mut chars = swap.chars();
      return chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect());
   }
   swap.to_owned()
}

fn phonetic(word: &str) -> String {
   let word = word.replace("th", "d").replace(['r', 'l'], "w").replace("ove", "uv");
   let mut out = String::with_capacity(word.len() + 4);
   let mut chars = word.chars().peekable();
   while let Some(c) = chars.next() {
      out.push(c);
      if c == 'n' && chars.peek().is_some_and(|next| "aeiou".contains(*next)) {
         out.push('y');
      }
   }
   if let Some(stem) = out.strip_suffix("ing") {
      return format!("{stem}in");
   }
   out
}

/// One word in nya speak, keeping its capitals.
#[must_use]
pub fn word(token: &str) -> String {
   let lower = token.to_lowercase();
   let swap = WORDS.iter().find(|(from, _)| *from == lower).map_or_else(|| phonetic(&lower), |(_, to)| (*to).to_owned());
   keep_case(token, &swap)
}

/// The length of a word at the start of `rest`: letters, with one `'letters` on the end,
/// where the next byte is not a letter, digit or underscore. Zero when there is none.
fn word_len(rest: &[u8]) -> usize {
   let letters = rest.iter().take_while(|b| b.is_ascii_alphabetic()).count();
   if letters == 0 {
      return 0;
   }
   if rest.get(letters) == Some(&b'\'') {
      let tail = rest[letters + 1..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
      let end = letters + 1 + tail;
      if tail > 0 && !rest.get(end).is_some_and(|&b| is_word(b)) {
         return end;
      }
   }
   if rest.get(letters).is_some_and(|&b| is_word(b)) { 0 } else { letters }
}

fn core(text: &str, stutter: bool, rng: &mut Rng) -> String {
   let bytes = text.as_bytes();
   let mut out = String::with_capacity(text.len() + 16);
   let mut rolled = !stutter;
   let mut at = 0;
   let mut part_start = 0;
   while at < text.len() {
      let rest = &text[at..];
      if let Some(len) = protected(rest) {
         out.push_str(&rest[..len]);
         at += len;
         part_start = at;
         continue;
      }
      let after_space = at == part_start || bytes[at - 1].is_ascii_whitespace();
      let word_start = at == 0 || !is_word(bytes[at - 1]);
      if bytes[at] == b'!' && after_space {
         let name = rest[1..].bytes().take_while(|&b| is_word(b)).count();
         if name > 0 {
            let tilde = usize::from(rest.as_bytes().get(name + 1) == Some(&b'~'));
            out.push_str(&rest[1..=name]);
            out.push('-');
            out.push_str(rng.pick(HONORIFICS));
            out.push('~');
            at += 1 + name + tilde;
            rolled = true;
            continue;
         }
      }
      let len = if word_start { word_len(&bytes[at..]) } else { 0 };
      if len > 0 {
         let swapped = word(&rest[..len]);
         if !rolled {
            rolled = true;
            if swapped.len() >= 4 && swapped.starts_with(|c: char| c.is_ascii_alphabetic()) && rng.chance(15) {
               out.push_str(&swapped[..1]);
               out.push('-');
            }
         }
         out.push_str(&swapped);
         at += len;
         continue;
      }
      let skip = if is_word(bytes[at]) {
         rest.bytes().take_while(|&b| is_word(b)).count()
      } else {
         rest.chars().next().map_or(1, char::len_utf8)
      };
      out.push_str(&rest[..skip]);
      at += skip;
   }
   out
}

fn is_end_mark(c: char) -> bool {
   matches!(c, '!' | '?' | '.' | '…')
}

/// Where a face may go after the first sentence: past its marks and one closing quote or
/// bracket, when spaces follow.
fn first_sentence_end(text: &str) -> Option<usize> {
   let chars: Vec<(usize, char)> = text.char_indices().collect();
   for (i, &(_, c)) in chars.iter().enumerate() {
      if !is_end_mark(c) {
         continue;
      }
      let mut j = i + 1;
      if chars.get(j).is_some_and(|&(_, c)| matches!(c, '"' | '\'' | ')' | ']')) {
         j += 1;
      }
      if chars.get(j).is_some_and(|&(_, c)| c == ' ') {
         return Some(chars[j].0);
      }
   }
   None
}

fn finish(text: &str, faces: bool, tildes: bool, rng: &mut Rng) -> String {
   let mut out = text.to_owned();
   if tildes && out.chars().last().is_some_and(|c| !c.is_whitespace() && c != '~') {
      let marks = out.chars().rev().take_while(|&c| is_end_mark(c)).map(char::len_utf8).sum::<usize>();
      out.insert(out.len() - marks, '~');
   }
   if faces {
      let end_face = rng.pick(FACES);
      if let Some(at) = first_sentence_end(&out)
         && rng.chance(40)
      {
         out.insert_str(at, &format!(" {}", rng.pick(FACES)));
      }
      if units(&out) + units(end_face) < LIMIT {
         out.push(' ');
         out.push_str(end_face);
      }
   }
   out
}

/// The whole message in nya speak, kept under Discord's limit.
#[must_use]
pub fn nyaaify(text: &str, style: Style, rng: &mut Rng) -> String {
   if text.trim().is_empty() {
      return text.to_owned();
   }
   let core = core(text, style.stutter, rng);
   let done = finish(&core, style.faces, style.tildes, rng);
   if units(&done) <= LIMIT {
      return done;
   }
   let plain = finish(&core, false, style.tildes, rng);
   if units(&plain) <= LIMIT {
      return plain;
   }
   let mut count = 0;
   core.chars()
      .take_while(|c| {
         count += c.len_utf16();
         count <= LIMIT
      })
      .collect()
}

/// `!name` or `!name Atlas` or `!Atlas` on its own becomes a cute name like `Atlas-chan~`.
#[must_use]
pub fn name(text: &str, faces: bool, rng: &mut Rng) -> Option<String> {
   let lower = text.get(..5).map(str::to_ascii_lowercase);
   let base = if lower.as_deref() == Some("!name") && !text.as_bytes().get(5).is_some_and(|&b| is_word(b)) {
      text[5..].split_whitespace().next().map(str::to_owned)
   } else {
      let shorthand = text.strip_prefix('!').filter(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))?;
      Some(shorthand.to_owned())
   };
   let base = base.unwrap_or_else(|| rng.pick(CUTE_NAMES).to_owned());
   let honorific = rng.pick(HONORIFICS);
   let face = if faces { format!(" {}", rng.pick(FACES)) } else { String::new() };
   Some(format!("{base}-{honorific}~{face}"))
}

/// What goes out for a typed message: `\` at the start sends the rest as typed, and slash
/// commands are left alone.
#[must_use]
pub fn outgoing(text: &str, style: Style, rng: &mut Rng) -> String {
   if let Some(rest) = text.strip_prefix('\\')
      && !rest.is_empty()
   {
      return rest.to_owned();
   }
   if text.starts_with('/') {
      return text.to_owned();
   }
   nyaaify(text, style, rng)
}

/// Reads a shortcut like `ctrl+alt+n` into its key and Ctrl, Shift and Alt.
#[must_use]
pub fn shortcut(text: &str) -> Option<(String, bool, bool, bool)> {
   let mut key = None;
   let (mut ctrl, mut shift, mut alt) = (false, false, false);
   for part in text.split('+').map(|part| part.trim().to_lowercase()) {
      match part.as_str() {
         "ctrl" | "control" => ctrl = true,
         "shift" => shift = true,
         "alt" => alt = true,
         "" => return None,
         other => key = Some(other.to_owned()),
      }
   }
   let key = key?;
   (ctrl || alt).then_some((key, ctrl, shift, alt))
}

/// A JSON string literal for `text`, for swapping an edit's content.
#[must_use]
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
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn quotes_json() {
      assert_eq!(quote("a\"b\\c\nd\u{1}"), r#""a\"b\\c\nd\u0001""#);
   }

   const PLAIN: Style = Style { faces: false, tildes: false, stutter: false };

   #[test]
   fn words_and_sounds() {
      let mut rng = Rng::new(1);
      assert_eq!(nyaaify("Hello you're my friend", PLAIN, &mut rng), "Hewwo nyure mya fwiend");
      assert_eq!(nyaaify("THANKS really", PLAIN, &mut rng), "THANKIES weally");
      assert_eq!(word("nothing"), "nyodin");
      assert_eq!(word("Running"), "Wunnyin");
   }

   #[test]
   fn protected_parts_stay() {
      let mut rng = Rng::new(2);
      let text = "hello `the code` https://the.link/hello <@123> <:the:45> <t:99:R> :the: abc1 the_x";
      assert_eq!(
         nyaaify(text, PLAIN, &mut rng),
         "hewwo `the code` https://the.link/hello <@123> <:the:45> <t:99:R> :the: abc1 the_x"
      );
      assert_eq!(nyaaify("```\nthe\n``` the", PLAIN, &mut rng), "```\nthe\n``` da");
   }

   #[test]
   fn tildes_go_before_marks() {
      let mut rng = Rng::new(3);
      let style = Style { tildes: true, ..PLAIN };
      assert_eq!(nyaaify("yes!!", style, &mut rng), "nyes~!!");
      assert_eq!(nyaaify("yes", style, &mut rng), "nyes~");
      assert_eq!(nyaaify("yes~", style, &mut rng), "nyes~");
   }

   #[test]
   fn faces_end_the_message() {
      let mut rng = Rng::new(4);
      let out = nyaaify("hi", Style { faces: true, ..PLAIN }, &mut rng);
      assert!(FACES.iter().any(|face| out == format!("hii {face}")), "{out}");
   }

   #[test]
   fn honorific_names() {
      let mut rng = Rng::new(5);
      let out = nyaaify("hi !atlas there", PLAIN, &mut rng);
      assert!(out.starts_with("hii atlas-") && out.ends_with("~ dewe"), "{out}");
      assert_eq!(nyaaify("a!b", PLAIN, &mut rng), "a!b");
      let named = name("!name Atlas", false, &mut rng).unwrap();
      assert!(named.starts_with("Atlas-") && named.ends_with('~'), "{named}");
      assert!(name("!Mochi", false, &mut rng).unwrap().starts_with("Mochi-"));
      assert!(name("!names", false, &mut rng).unwrap().starts_with("names-"));
      assert!(name("!name", false, &mut rng).is_some());
      assert_eq!(name("hi !there", false, &mut rng), None);
      assert_eq!(name("!two words", false, &mut rng), None);
   }

   #[test]
   fn escapes_and_commands() {
      let mut rng = Rng::new(6);
      assert_eq!(outgoing("\\hello", PLAIN, &mut rng), "hello");
      assert_eq!(outgoing("/hello", PLAIN, &mut rng), "/hello");
   }

   #[test]
   fn stays_under_the_limit() {
      let mut rng = Rng::new(7);
      let long = "hello ".repeat(400);
      let out = nyaaify(&long, Style { faces: true, tildes: true, stutter: true }, &mut rng);
      assert!(units(&out) <= LIMIT);
   }
}
