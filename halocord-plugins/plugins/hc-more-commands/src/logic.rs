//! The text side of More Commands: the command list, the random picks and every text change.
//! Std only, so it tests on the host.

/// Which settings switch turns a command on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
   Faces,
   Fun,
   Text,
   Pictures,
   Local,
}

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
   /// Your message with a face after it.
   Face(&'static str),
   Choose,
   Roll,
   Flip,
   Ask,
   Number,
   GifRoulette,
   Transform,
   WordCount,
   Mock,
   Slap,
   Freaky,
   Morse,
   Uwu,
   Animal,
   Neko,
   Ping,
   Echo,
   Time,
}

#[derive(Debug, Clone, Copy)]
pub struct Spec {
   pub name:        &'static str,
   pub description: &'static str,
   pub group:       Group,
   pub kind:        Kind,
}

const fn face(name: &'static str, art: &'static str, description: &'static str) -> Spec {
   Spec {
      name,
      description,
      group: Group::Faces,
      kind: Kind::Face(art),
   }
}

const fn spec(name: &'static str, description: &'static str, group: Group, kind: Kind) -> Spec {
   Spec {
      name,
      description,
      group,
      kind,
   }
}

/// Every command, in the order Equicord listed them.
pub const COMMANDS: &[Spec] = &[
   spec("choose", "Picks one of a comma-separated list", Group::Fun, Kind::Choose),
   spec("rolldice", "Rolls a die with as many sides as you say", Group::Fun, Kind::Roll),
   spec("flipcoin", "Flips a coin", Group::Fun, Kind::Flip),
   spec("ask", "Answers a yes or no question", Group::Fun, Kind::Ask),
   spec("randomnumber", "Picks a whole number between two values", Group::Fun, Kind::Number),
   spec(
      "gifroulette",
      "Sends one of your favourite GIFs at random",
      Group::Fun,
      Kind::GifRoulette,
   ),
   spec(
      "transform",
      "Changes your text's case, repeats or reverses it",
      Group::Text,
      Kind::Transform,
   ),
   spec("wordcount", "Counts the words in your text", Group::Text, Kind::WordCount),
   spec("mock", "wRiTeS yOuR tExT lIkE tHiS", Group::Text, Kind::Mock),
   spec("slap", "Slaps someone around a bit with a large trout", Group::Text, Kind::Slap),
   spec("freaky", "Writes your text in fancy script letters", Group::Text, Kind::Freaky),
   spec(
      "morse",
      "Turns text into Morse code, or Morse code back into text",
      Group::Text,
      Kind::Morse,
   ),
   spec("uwuify", "uwuifies your text", Group::Text, Kind::Uwu),
   spec("randomanimal", "Sends a random cat or dog picture", Group::Pictures, Kind::Animal),
   spec("nekos", "Sends a random neko picture", Group::Pictures, Kind::Neko),
   spec("ping", "Answers Pong, only to you", Group::Local, Kind::Ping),
   spec("echo", "Shows your text back, only to you", Group::Local, Kind::Echo),
   spec("gettime", "Shows the time now, only to you", Group::Local, Kind::Time),
   face("lenny", "( ͡° ͜ʖ ͡°)", "Your message with a lenny face"),
   face("dissatisfaction", "＞﹏＜", "Your message with ＞﹏＜"),
   face("smug", "ಠ_ಠ", "Your message with ಠ_ಠ"),
   face("happy", "ヽ(´▽`)/", "Your message with ヽ(´▽`)/"),
   face("crying", "ಥ_ಥ", "Your message with ಥ_ಥ"),
   face("angry", "ヽ(｀Д´)ﾉ", "Your message with ヽ(｀Д´)ﾉ"),
   face("anger", "ヽ(ｏ`皿′ｏ)ﾉ", "Your message with ヽ(ｏ`皿′ｏ)ﾉ"),
   face("joy", "<(￣︶￣)>", "Your message with <(￣︶￣)>"),
   face("blush", "૮ ˶ᵔ ᵕ ᵔ˶ ა", "Your message with ૮ ˶ᵔ ᵕ ᵔ˶ ა"),
   face("confused", "(•ิ_•ิ)?", "Your message with (•ิ_•ิ)?"),
   face("sleeping", "(ᴗ_ᴗ)", "Your message with (ᴗ_ᴗ)"),
   face("laughing", "o(≧▽≦)o", "Your message with o(≧▽≦)o"),
   face("giving", "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "Your message with (ﾉ◕ヮ◕)ﾉ*:･ﾟ✧"),
   face("peace", "✌(◕‿-)✌", "Your message with ✌(◕‿-)✌"),
   face("ending1", "Ꮺ ָ࣪ ۰ ͙⊹", "Your message with Ꮺ ָ࣪ ۰ ͙⊹"),
   face("uwu", "(>⩊<)", "Your message with (>⩊<)"),
   face("comfy", "(─‿‿─)♡", "Your message with (─‿‿─)♡"),
   face("lovehappy", "(*≧ω≦*)", "Your message with (*≧ω≦*)"),
   face("loveee", "(⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)", "Your message with (⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)"),
   face("give", "(ノ= ⩊ = )ノ", "Your message with (ノ= ⩊ = )ノ"),
   face("lovegive", "ღゝ◡╹)ノ♡", "Your message with ღゝ◡╹)ノ♡"),
   face("music", "(￣▽￣)/♫•¨•.¸¸♪", "Your message with (￣▽￣)/♫•¨•.¸¸♪"),
   face("stars", ".𖥔 ݁ ˖๋ ࣭ ⭑", "Your message with .𖥔 ݁ ˖๋ ࣭ ⭑"),
   face("lovegiving", "⸜(｡˃ ᵕ ˂ )⸝♡", "Your message with ⸜(｡˃ ᵕ ˂ )⸝♡"),
];

/// A small random source seeded from the clock. Fine for dice; never for secrets.
pub struct Rng(u64);

impl Rng {
   #[must_use]
   pub fn new(seed: u64) -> Self {
      Self(seed ^ 0x9e37_79b9_7f4a_7c15)
   }

   pub fn next(&mut self) -> u64 {
      // splitmix64
      self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
      let mut z = self.0;
      z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
      z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
      z ^ (z >> 31)
   }

   /// A number in `0..n`, or 0 when `n` is 0.
   pub fn below(&mut self, n: u64) -> u64 {
      if n == 0 { 0 } else { self.next() % n }
   }

   pub fn pick<'a, T>(&mut self, list: &'a [T]) -> Option<&'a T> {
      let len = u64::try_from(list.len()).ok()?;
      list.get(usize::try_from(self.below(len)).ok()?)
   }
}

/// One of the comma-separated `choices`, or `None` when there are none.
#[must_use]
pub fn choose(choices: &str, rng: &mut Rng) -> Option<String> {
   let list: Vec<&str> = choices.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
   rng.pick(&list).map(|choice| format!("I choose: {choice}"))
}

#[must_use]
pub fn roll(sides: i64, rng: &mut Rng) -> String {
   let sides = sides.clamp(2, 1_000_000);
   let roll = rng.below(sides.unsigned_abs()) + 1;
   format!("You rolled a {roll} on a d{sides}!")
}

#[must_use]
pub fn flip(rng: &mut Rng) -> String {
   let side = if rng.below(2) == 0 { "Heads" } else { "Tails" };
   format!("The coin landed on: {side}")
}

pub const ANSWERS: &[&str] =
   &["Yes", "No", "Maybe", "Ask again later", "Definitely not", "It is certain"];

#[must_use]
pub fn ask(question: &str, rng: &mut Rng) -> String {
   let answer = rng.pick(ANSWERS).copied().unwrap_or("Maybe");
   let question = question.trim();
   if question.is_empty() { answer.to_owned() } else { format!("{question} - {answer}") }
}

#[must_use]
pub fn number(min: i64, max: i64, rng: &mut Rng) -> String {
   let (low, high) = if min <= max { (min, max) } else { (max, min) };
   let span = high.abs_diff(low).saturating_add(1);
   let offset = rng.below(span);
   let value = i128::from(low) + i128::from(offset);
   format!("Random number between {low} and {high}: {value}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
   Lower,
   Upper,
   Same,
}

/// `text` in `case`, reversed when asked, then repeated `times` (1 to 50).
#[must_use]
pub fn transform(text: &str, case: Case, times: i64, reverse: bool) -> String {
   let mut out = match case {
      Case::Lower => text.to_lowercase(),
      Case::Upper => text.to_uppercase(),
      Case::Same => text.to_owned(),
   };
   if reverse {
      out = out.chars().rev().collect();
   }
   let times = usize::try_from(times.clamp(1, 50)).unwrap_or(1);
   out.repeat(times)
}

#[must_use]
pub fn word_count(text: &str) -> String {
   match text.split_whitespace().count() {
      1 => "The message contains 1 word.".to_owned(),
      n => format!("The message contains {n} words."),
   }
}

/// Every second letter upper case, the rest lower, as Equicord did.
#[must_use]
pub fn mock(text: &str) -> String {
   text
      .chars()
      .enumerate()
      .flat_map(|(at, c)| {
         let upper = at % 2 == 1;
         let out: Vec<char> =
            if upper { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
         out
      })
      .collect()
}

#[must_use]
pub fn slap(me: u64, victim: &str) -> String {
   format!("<@{me}> slaps {victim} around a bit with a large trout")
}

/// `text` in Mathematical Bold Script letters, with an optional ending.
#[must_use]
pub fn freaky(text: &str, ending: Option<&str>) -> String {
   let text = if text.trim().is_empty() { "freaky" } else { text.trim() };
   let mut out: String = text
      .chars()
      .map(|c| {
         let base = match c {
            'A'..='Z' => 0x1d4d0 + (c as u32 - 'A' as u32),
            'a'..='z' => 0x1d4ea + (c as u32 - 'a' as u32),
            _ => return c,
         };
         char::from_u32(base).unwrap_or(c)
      })
      .collect();
   if let Some(ending) = ending {
      out.push(' ');
      out.push_str(ending);
   }
   out
}

const MORSE: &[(char, &str)] = &[
   ('A', ".-"),
   ('B', "-..."),
   ('C', "-.-."),
   ('D', "-.."),
   ('E', "."),
   ('F', "..-."),
   ('G', "--."),
   ('H', "...."),
   ('I', ".."),
   ('J', ".---"),
   ('K', "-.-"),
   ('L', ".-.."),
   ('M', "--"),
   ('N', "-."),
   ('O', "---"),
   ('P', ".--."),
   ('Q', "--.-"),
   ('R', ".-."),
   ('S', "..."),
   ('T', "-"),
   ('U', "..-"),
   ('V', "...-"),
   ('W', ".--"),
   ('X', "-..-"),
   ('Y', "-.--"),
   ('Z', "--.."),
   ('0', "-----"),
   ('1', ".----"),
   ('2', "..---"),
   ('3', "...--"),
   ('4', "....-"),
   ('5', "....."),
   ('6', "-...."),
   ('7', "--..."),
   ('8', "---.."),
   ('9', "----."),
   (' ', "/"),
];

#[must_use]
pub fn is_morse(text: &str) -> bool {
   let text = text.trim();
   !text.is_empty() && text.chars().all(|c| matches!(c, '.' | '-' | '/' | ' '))
}

/// Morse code for `text`, or text for Morse code, whichever it is.
#[must_use]
pub fn morse(text: &str) -> String {
   if is_morse(text) {
      let raw: String = text
         .split(' ')
         .filter_map(|code| MORSE.iter().find(|(_, m)| *m == code).map(|(c, _)| *c))
         .collect::<String>()
         .to_lowercase();
      let mut chars = raw.chars();
      return match chars.next() {
         Some(first) => first.to_uppercase().chain(chars).collect(),
         None => String::new(),
      };
   }
   text
      .to_uppercase()
      .chars()
      .filter_map(|c| MORSE.iter().find(|(m, _)| *m == c).map(|(_, code)| *code))
      .collect::<Vec<_>>()
      .join(" ")
}

pub const ENDINGS: &[&str] = &[
   "rawr x3", "OwO", "UwU", "o.O", "-.-", ">w<", "(⑅˘꒳˘)", "(ꈍᴗꈍ)", "(˘ω˘)", "(U ᵕ U❁)", "σωσ",
   "òωó", "(///ˬ///✿)", "(U ﹏ U)", "( ͡o ω ͡o )", "ʘwʘ", ":3", ":3", ":3", "XD", "nyaa~~", "mya",
   ">_<", "😳", "🥺", "😳😳😳", "rawr", "^^", "^^;;", "(ˆ ﻌ ˆ)♡", "^•ﻌ•^", "/(^•ω•^)", "(✿oωo)",
];

const SWAPS: &[(&str, &str)] = &[
   ("small", "smol"),
   ("cute", "kawaii"),
   ("fluff", "floof"),
   ("love", "luv"),
   ("stupid", "baka"),
   ("what", "nani"),
   ("meow", "nya"),
   ("hello", "hewwo"),
];

/// One word uwuified: a whole-word swap when it has one, else `n` before a vowel becomes `ny`
/// and `l` and `r` become `w`.
fn uwu_word(word: &str) -> String {
   if word.starts_with("https://") || word.starts_with("http://") || word.starts_with('<') {
      return word.to_owned();
   }
   let mut chars = word.chars();
   if let Some(first) = chars.next()
      && chars.all(|c| c == first)
   {
      return word.to_owned();
   }
   let core = word.trim_matches(|c: char| !c.is_alphanumeric());
   if let Some((_, to)) = SWAPS.iter().find(|(from, _)| core.eq_ignore_ascii_case(from)) {
      return word.replacen(core, to, 1);
   }
   let chars: Vec<char> = word.chars().collect();
   let mut out = String::with_capacity(word.len() + 4);
   for (at, &c) in chars.iter().enumerate() {
      match c {
         'l' | 'r' => out.push('w'),
         'n' if matches!(chars.get(at + 1), Some('a' | 'e' | 'o')) => out.push_str("ny"),
         _ => out.push(c),
      }
   }
   out
}

/// `text` uwuified with a random ending, leaving links, mentions and code spans alone.
#[must_use]
pub fn uwuify(text: &str, rng: &mut Rng) -> String {
   let mut out = String::with_capacity(text.len() + 12);
   let mut code = false;
   let mut word = String::new();
   let flush = |word: &mut String, out: &mut String, code: bool| {
      if !word.is_empty() {
         out.push_str(&if code { word.clone() } else { uwu_word(word) });
         word.clear();
      }
   };
   for c in text.chars() {
      if c == '`' {
         flush(&mut word, &mut out, code);
         code = !code;
         out.push(c);
      } else if c.is_whitespace() {
         flush(&mut word, &mut out, code);
         out.push(c);
      } else {
         word.push(c);
      }
   }
   flush(&mut word, &mut out, code);
   if let Some(ending) = rng.pick(ENDINGS) {
      if !out.is_empty() {
         out.push(' ');
      }
      out.push_str(ending);
   }
   out
}

/// Your message with `art` after it.
#[must_use]
pub fn with_face(message: &str, art: &str) -> String {
   let message = message.trim();
   if message.is_empty() { art.to_owned() } else { format!("{message} {art}") }
}

/// The command's name with the prefix from settings, or `None` when that cannot be a name.
#[must_use]
pub fn command_name(prefix: &str, name: &str) -> Option<String> {
   let name = format!("{}{name}", prefix.trim().trim_start_matches('/')).to_lowercase();
   let ok = (1..=32).contains(&name.chars().count())
      && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
   ok.then_some(name)
}

/// `text` read as hex, as SQLite's `hex()` writes a blob.
#[must_use]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
   let text = text.trim().as_bytes();
   if !text.len().is_multiple_of(2) {
      return None;
   }
   let digit = |byte: u8| (byte as char).to_digit(16);
   text
      .chunks(2)
      .map(|pair| u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok())
      .collect()
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
   let mut value = 0_u64;
   for shift in (0..64).step_by(7) {
      let byte = *bytes.get(*at)?;
      *at += 1;
      value |= u64::from(byte & 0x7f) << shift;
      if byte < 0x80 {
         return Some(value);
      }
   }
   None
}

/// The length-delimited fields numbered `number` in a protobuf message.
fn bytes_fields(bytes: &[u8], number: u64) -> Vec<&[u8]> {
   let mut out = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let Some(key) = varint(bytes, &mut at) else { break };
      match key & 7 {
         0 => {
            if varint(bytes, &mut at).is_none() {
               break;
            }
         },
         1 => at += 8,
         5 => at += 4,
         2 => {
            let Some(len) = varint(bytes, &mut at).and_then(|len| usize::try_from(len).ok())
            else {
               break;
            };
            let Some(value) = bytes.get(at..at.saturating_add(len)) else { break };
            at += len;
            if key >> 3 == number {
               out.push(value);
            }
         },
         _ => break,
      }
   }
   out
}

/// The favourite GIF links in a `FrecencyUserSettings` blob.
#[must_use]
pub fn favorite_gifs(settings: &[u8]) -> Vec<String> {
   let Some(list) = bytes_fields(settings, 2).into_iter().next() else { return Vec::new() };
   bytes_fields(list, 1)
      .into_iter()
      .filter_map(|entry| bytes_fields(entry, 1).into_iter().next())
      .map(|url| String::from_utf8_lossy(url).into_owned())
      .filter(|url| !url.trim().is_empty())
      .collect()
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

   #[test]
   fn names_are_unique_and_valid() {
      let mut names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
      assert_eq!(names.len(), 42);
      names.sort_unstable();
      names.dedup();
      assert_eq!(names.len(), 42);
      for spec in COMMANDS {
         assert!(command_name("", spec.name).is_some(), "{}", spec.name);
         assert!(spec.description.chars().count() <= 100, "{}", spec.name);
      }
      assert_eq!(COMMANDS.iter().filter(|c| c.group == Group::Faces).count(), 24);
      assert_eq!(command_name("mc-", "flipcoin").as_deref(), Some("mc-flipcoin"));
      assert_eq!(command_name("a b", "flipcoin"), None);
   }

   #[test]
   fn random_picks_stay_in_range() {
      let mut rng = Rng::new(42);
      for _ in 0..500 {
         let rolled: u64 = roll(6, &mut rng)
            .trim_start_matches("You rolled a ")
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
         assert!((1..=6).contains(&rolled));
         let n: i64 = number(5, -5, &mut rng).rsplit(' ').next().unwrap().parse().unwrap();
         assert!((-5..=5).contains(&n));
      }
      assert_eq!(number(i64::MIN, i64::MAX, &mut rng).is_empty(), false);
      assert!(choose(" a, b ,c", &mut rng).unwrap().starts_with("I choose: "));
      assert_eq!(choose(" , ", &mut rng), None);
      assert!(flip(&mut rng).ends_with("Heads") || flip(&mut rng).ends_with("Tails"));
      assert!(ask("Is it?", &mut rng).starts_with("Is it? - "));
   }

   #[test]
   fn text_changes() {
      assert_eq!(transform("Abc", Case::Upper, 2, true), "CBACBA");
      assert_eq!(transform("Abc", Case::Lower, 0, false), "abc");
      assert_eq!(word_count("one  two\nthree"), "The message contains 3 words.");
      assert_eq!(word_count("one"), "The message contains 1 word.");
      assert_eq!(mock("hello"), "hElLo");
      assert_eq!(slap(1, "<@2>"), "<@1> slaps <@2> around a bit with a large trout");
      assert_eq!(freaky("Ab!", None), "𝓐𝓫!");
      assert_eq!(freaky(" ", Some("❤️")), "𝓯𝓻𝓮𝓪𝓴𝔂 ❤️");
      assert_eq!(morse("SOS hi"), "... --- ... / .... ..");
      assert_eq!(morse("... --- ..."), "Sos");
      assert_eq!(with_face("hi ", "ಠ_ಠ"), "hi ಠ_ಠ");
      assert_eq!(with_face("", "ಠ_ಠ"), "ಠ_ಠ");
   }

   #[test]
   fn uwu_keeps_links_and_code() {
      let mut rng = Rng::new(7);
      let out = uwuify("hello world `real code` https://ex.ample/really", &mut rng);
      assert!(out.starts_with("hewwo wowwd `real code` https://ex.ample/really "), "{out}");
      assert!(ENDINGS.iter().any(|e| out.ends_with(e)));
      assert!(uwuify("no", &mut rng).starts_with("nyo "));
      assert!(uwuify("Cute!", &mut rng).starts_with("kawaii! "));
   }

   #[test]
   fn reads_gif_links() {
      // FrecencyUserSettings { 2: { 1: { 1: "u1" }, 1: { 1: "u2", 2: {..} } } }
      let entry1 = [0x0a, 0x02, b'u', b'1'];
      let entry2 = [0x0a, 0x02, b'u', b'2', 0x12, 0x02, 0x08, 0x01];
      let mut list = vec![0x0a, 4];
      list.extend_from_slice(&entry1);
      list.extend_from_slice(&[0x0a, 8]);
      list.extend_from_slice(&entry2);
      let mut blob = vec![0x08, 0x05, 0x12, u8::try_from(list.len()).unwrap()];
      blob.extend_from_slice(&list);
      assert_eq!(favorite_gifs(&blob), ["u1", "u2"]);
      assert!(favorite_gifs(&[0x08, 0x01]).is_empty());
      assert_eq!(unhex("0a0B"), Some(vec![10, 11]));
   }
}
