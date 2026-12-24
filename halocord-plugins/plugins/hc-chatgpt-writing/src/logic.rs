//! ChatGPTWriting's local touches, as in TestCord's plugin: despite the name it calls no
//! AI. It fixes common typos, then adds a kaomoji or an emoji picked by the mood of the
//! message. The pick comes from a caller seed so tests stay exact.

/// The mood the original reads from keywords, in its check order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
   Happy,
   Sad,
   Angry,
   Confused,
   Loving,
   Smug,
   Excited,
   Sleepy,
   Crying,
   Default,
}

fn word_char(letter: char) -> bool {
   letter.is_ascii_alphanumeric() || letter == '_'
}

/// Whether `term` occurs in `lower` with a word edge at both ends, like the original's `\b` groups.
fn has_term(lower: &str, term: &str) -> bool {
   let letters: Vec<char> = lower.chars().collect();
   let needle: Vec<char> = term.chars().collect();
   if needle.is_empty() || needle.len() > letters.len() {
      return false;
   }
   (0..=letters.len() - needle.len()).any(|at| {
      let before_ok = at == 0 || !word_char(letters[at - 1]);
      let end = at + needle.len();
      let after_ok = end == letters.len() || !word_char(letters[end]);
      before_ok && after_ok && letters[at..end] == needle[..]
   })
}

fn has_any(lower: &str, terms: &[&str]) -> bool {
   terms.iter().any(|term| has_term(lower, term))
}

/// The mood of a message, checking the original's lists in its order.
#[must_use]
pub fn detect_tone(content: &str) -> Tone {
   let lower = content.to_lowercase();
   if has_any(&lower, &["happy", "glad", "excited", "love", "amazing", "awesome", "great", "wonderful", "fantastic", "joy", "yay", "woohoo"]) {
      Tone::Happy
   } else if has_any(&lower, &["sad", "cry", "tears", "miss", "lonely", "unhappy", "upset", "depressed", "unfortunately", "sorry"]) {
      Tone::Sad
   } else if has_any(&lower, &["angry", "mad", "furious", "hate", "annoying", "stupid", "idiot", "worst", "rage"]) {
      Tone::Angry
   } else if has_any(&lower, &["confused", "confusing", "what", "why", "how", "question", "don't understand"]) {
      Tone::Confused
   } else if has_any(&lower, &["love", "love you", "love you so much", "crush", "heart", "valentine", "babe"]) {
      Tone::Loving
   } else if has_any(&lower, &["satisfy", "proud", "nice", "perfect", "better", "well", "obviously", "of course"]) {
      Tone::Smug
   } else if has_any(&lower, &["excited", "wow", "omg", "holy", "amazing", "incredible", "can't wait", "soon"]) {
      Tone::Excited
   } else if has_any(&lower, &["tired", "sleepy", "exhausted", "sleep", "bed", "goodnight", "night", "zzz"]) {
      Tone::Sleepy
   } else if has_any(&lower, &["cry", "crying", "sob", "tears", "sobs"]) {
      Tone::Crying
   } else {
      Tone::Default
   }
}

const KAOMOJI: &[&[&str]] = &[
   &["ヽ(´▽`)/", "<(￣︶￣)>", "o(≧▽≦)o", "(─‿‿─)♡", "(*≧ω≦*)"],
   &["ಥ_ಥ", "(´・ω・`)", "(╥_╥)", "｡ﾟ･ (>﹏<) ･ﾟ｡", "(ノ_<。)"],
   &["ヽ(｀Д´)ﾉ", "ヽ(ｏ`皿′ｏ)ﾉ", "(╬ Ò﹏Ó)", "┌∩┐(◣_◢)┌∩┐", "┻━┻ ︵ヽ(`Д´)ﾉ︵ ┻━┻"],
   &["(•ิ_•ิ)?", "(◎_◎;)", "(－ω－)", "(・_・ヂ", "(?_?)"],
   &["(⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)", "ღゝ◡╹)ノ♡", "♥‿♥", "(´∀`)♡", "(◕‿◕)♡"],
   &["ಠ_ಠ", "(￣ー￣)", "(~_~)", "(↼_↼)", "¬_¬"],
   &["(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "✌(◕‿-)✌", "(≧◡≦)", "o(*≧▽≦)o", "ヾ(^▽^*)"],
   &["(ᴗ_ᴗ)", "(－ω－) zzZ", "(。-ω-)zzz", "(-.-)Zzz...", "(˘ω˘)"],
   &["(ಥ﹏ಥ)", "o(╥﹏╥)o", "(;_;)", "(ノ_<。)", "(T_T)"],
   &["(◕‿◕)", "( ˘ᴗ˘ )", "(｡•̀ᴗ-)✧", "(*ᴗ͈ˬᴗ͈)", "( ˘◡˘ )"],
];

const EMOJIS: &[&[&str]] = &[
   &["😊", "😄", "🥰", "✨", "💕"],
   &["😢", "💔", "😞", "🥺", "💧"],
   &["😠", "😤", "💢", "🔥", "😡"],
   &["😕", "🤔", "😵‍💫", "❓", "😬"],
   &["🥰", "💕", "😍", "❤️", "💖"],
   &["😏", "😌", "😎", "😼", "💅"],
   &["🎉", "🤩", "🙌", "💯", "🔥"],
   &["😴", "💤", "😪", "🥱", "😇"],
   &["😭", "😿", "💔", "🥺", "😩"],
   &["✨", "👍", "❤️", "😊", "💫"],
];

fn tone_at(tone: Tone) -> usize {
   match tone {
      Tone::Happy => 0,
      Tone::Sad => 1,
      Tone::Angry => 2,
      Tone::Confused => 3,
      Tone::Loving => 4,
      Tone::Smug => 5,
      Tone::Excited => 6,
      Tone::Sleepy => 7,
      Tone::Crying => 8,
      Tone::Default => 9,
   }
}

/// A kaomoji for the mood, picked by `seed`.
#[must_use]
pub fn kaomoji(tone: Tone, seed: u64) -> &'static str {
   let list = KAOMOJI[tone_at(tone)];
   list[(seed % list.len() as u64) as usize]
}

/// An emoji for the mood, picked by `seed`.
#[must_use]
pub fn emoji(tone: Tone, seed: u64) -> &'static str {
   let list = EMOJIS[tone_at(tone)];
   list[(seed % list.len() as u64) as usize]
}

const REPLACEMENTS: &[(&str, &str)] = &[
   ("teh", "the"),
   ("thier", "their"),
   ("recieve", "receive"),
   ("occured", "occurred"),
   ("seperate", "separate"),
   ("definately", "definitely"),
   ("accomodate", "accommodate"),
   ("occurence", "occurrence"),
   ("untill", "until"),
   ("becuase", "because"),
   ("writting", "writing"),
   ("truely", "truly"),
   ("happend", "happened"),
   ("wierd", "weird"),
   ("thats", "that's"),
   ("dont", "don't"),
   ("cant", "can't"),
   ("wont", "won't"),
   ("im", "I'm"),
   ("ive", "I've"),
   ("youre", "you're"),
   ("theyre", "they're"),
   ("were", "we're"),
   ("shouldve", "should've"),
   ("couldve", "could've"),
   ("wouldve", "would've"),
   ("doesnt", "doesn't"),
   ("isnt", "isn't"),
   ("wasnt", "wasn't"),
   ("hasnt", "hasn't"),
   ("havent", "haven't"),
   ("hadnt", "hadn't"),
   ("wouldnt", "wouldn't"),
   ("couldnt", "couldn't"),
   ("shouldnt", "shouldn't"),
   ("didnt", "didn't"),
   ("arent", "aren't"),
   ("aint", "ain't"),
   ("gonna", "gon na"),
   ("wanna", "want to"),
   ("gotta", "got to"),
   ("kinda", "kind of"),
   ("sorta", "sort of"),
   ("outta", "out of"),
   ("lemme", "let me"),
   ("gimme", "give me"),
];

fn replace_word(text: &str, wrong: &str, right: &str) -> String {
   let letters: Vec<char> = text.chars().collect();
   let needle: Vec<char> = wrong.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut at = 0;
   while at < letters.len() {
      let end = at + needle.len();
      let fits = end <= letters.len()
         && letters[at..end]
            .iter()
            .zip(&needle)
            .all(|(have, want)| have.to_lowercase().eq(want.to_lowercase()));
      let before_ok = at == 0 || !word_char(letters[at - 1]);
      let after_ok = end >= letters.len() || !word_char(letters[end]);
      if fits && before_ok && after_ok {
         out.push_str(right);
         at = end;
      } else {
         out.push(letters[at]);
         at += 1;
      }
   }
   out
}

/// The original's tidy-up: word fixes, a capital first letter, a full stop at the end,
/// and a capital after each sentence stop.
#[must_use]
pub fn autocorrect(content: &str) -> String {
   let mut out = content.to_owned();
   for (wrong, right) in REPLACEMENTS {
      out = replace_word(&out, wrong, right);
   }
   let mut letters: Vec<char> = out.chars().collect();
   if letters.first().is_some_and(|first| first.is_ascii_alphabetic()) {
      letters[0] = letters[0].to_ascii_uppercase();
   }
   while letters.last().is_some_and(|last| last.is_whitespace()) {
      letters.pop();
   }
   if !letters.is_empty() && !matches!(letters.last(), Some('.' | '!' | '?')) {
      letters.push('.');
   }
   let mut fixed: Vec<char> = Vec::with_capacity(letters.len());
   let mut index = 0;
   while index < letters.len() {
      let letter = letters[index];
      fixed.push(letter);
      if matches!(letter, '.' | '!' | '?') {
         let mut look = index + 1;
         while look < letters.len() && letters[look].is_whitespace() {
            fixed.push(letters[look]);
            look += 1;
         }
         if look < letters.len() && letters[look].is_ascii_lowercase() {
            fixed.push(letters[look].to_ascii_uppercase());
            index = look;
         } else {
            index = look.saturating_sub(1);
         }
      }
      index += 1;
   }
   fixed.into_iter().collect()
}

/// The message as it goes out, or `None` to leave it alone: code blocks and empty
/// messages are untouched, as in the original.
#[must_use]
pub fn enhance(content: &str, kaomoji_on: bool, emoji_on: bool, autocorrect_on: bool, seed: u64) -> Option<String> {
   let backticks = "`".repeat(3);
   if content.contains(&backticks) {
      return None;
   }
   let trimmed = content.trim();
   if trimmed.is_empty() {
      return None;
   }
   let tone = detect_tone(trimmed);
   let mut out = if autocorrect_on { autocorrect(trimmed) } else { trimmed.to_owned() };
   if kaomoji_on {
      out.push(' ');
      out.push_str(kaomoji(tone, seed));
   }
   if emoji_on {
      out.push(' ');
      out.push_str(emoji(tone, seed));
   }
   Some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tones_in_order() {
      assert_eq!(detect_tone("I am so happy today"), Tone::Happy);
      assert_eq!(detect_tone("sorry, I feel unhappy"), Tone::Sad);
      assert_eq!(detect_tone("that idiot made me mad"), Tone::Angry);
      assert_eq!(detect_tone("why is this confusing"), Tone::Confused);
      assert_eq!(detect_tone("well obviously"), Tone::Smug);
      assert_eq!(detect_tone("wow, can't wait"), Tone::Excited);
      assert_eq!(detect_tone("so tired, goodnight"), Tone::Sleepy);
      assert_eq!(detect_tone("just a plain note"), Tone::Default);
      // The happy list holds "love", so the loving list never wins, as in the original.
      assert_eq!(detect_tone("love you so much"), Tone::Happy);
      // Word edges: "saddlebag" holds no mood word.
      assert_eq!(detect_tone("saddlebag"), Tone::Default);
   }

   #[test]
   fn picks_by_seed() {
      assert_eq!(kaomoji(Tone::Happy, 0), "ヽ(´▽`)/");
      assert_eq!(kaomoji(Tone::Happy, 6), "<(￣︶￣)>");
      assert_eq!(emoji(Tone::Default, 0), "✨");
   }

   #[test]
   fn tidy_up() {
      assert_eq!(autocorrect("teh cat sat"), "The cat sat.");
      assert_eq!(autocorrect("i dont know. maybe teh dog"), "I don't know. Maybe the dog.");
      assert_eq!(autocorrect("already good!"), "Already good!");
      assert_eq!(autocorrect("didnt wanna go"), "Didn't want to go.");
   }

   #[test]
   fn enhance_skips_code_and_empty() {
      assert_eq!(enhance("```\nhi\n```", true, true, true, 0), None);
      assert_eq!(enhance("   ", true, true, true, 0), None);
      assert_eq!(
         enhance("  i am happy  ", true, false, true, 0),
         Some("I am happy. ヽ(´▽`)/".to_owned())
      );
      assert_eq!(enhance(" plain ", false, false, false, 0), Some("plain".to_owned()));
   }
}
