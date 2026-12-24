//! Language detection and the word-for-word scripts, kept free of host calls so
//! they can be tested.

/// The words that count a message as Toki Pona, sorted for searching.
pub const TOKI_WORDS: [&str; 138] = [
   "akesi",
   "ala",
   "alasa",
   "ale",
   "anpa",
   "ante",
   "anu",
   "awen",
   "elena",
   "en",
   "epiku",
   "esun",
   "ijo",
   "ike",
   "ilo",
   "inli",
   "insa",
   "jaki",
   "jan",
   "jasima",
   "jelo",
   "jo",
   "kala",
   "kalama",
   "kama",
   "kasi",
   "ken",
   "kepeken",
   "kijetesantakalu",
   "kili",
   "kin",
   "kipisi",
   "kiwen",
   "ko",
   "kokosila",
   "kon",
   "kule",
   "kulupu",
   "kute",
   "la",
   "lanpan",
   "lape",
   "lasina",
   "laso",
   "lawa",
   "leko",
   "len",
   "lete",
   "lili",
   "linja",
   "lipu",
   "loje",
   "lon",
   "luka",
   "lukin",
   "lupa",
   "ma",
   "mama",
   "mani",
   "meli",
   "meso",
   "mewika",
   "mi",
   "mije",
   "misikeke",
   "moku",
   "moli",
   "monsi",
   "monsuta",
   "mu",
   "mun",
   "musi",
   "mute",
   "namako",
   "nanpa",
   "nasa",
   "nasin",
   "nena",
   "ni",
   "nijon",
   "nimi",
   "noka",
   "oko",
   "olin",
   "ona",
   "open",
   "pakala",
   "pali",
   "palisa",
   "pan",
   "pana",
   "pi",
   "pilin",
   "pimeja",
   "pini",
   "pipi",
   "poka",
   "poki",
   "pona",
   "pu",
   "sama",
   "seli",
   "selo",
   "seme",
   "sewi",
   "sijelo",
   "sike",
   "sin",
   "sina",
   "sinpin",
   "sitelen",
   "soko",
   "sona",
   "soweli",
   "suli",
   "suno",
   "supa",
   "suwi",
   "tan",
   "taso",
   "tawa",
   "telo",
   "tenpo",
   "toki",
   "tomo",
   "tonsi",
   "tu",
   "unpa",
   "usawi",
   "uta",
   "utala",
   "walo",
   "wan",
   "waso",
   "wawa",
   "weka",
   "wile",
   "yupekosi",
];

/// Google's language names by code, "auto" first.
pub const LANGUAGES: [(&str, &str); 136] = [
   ("auto", "Detect language"),
   ("af", "Afrikaans"),
   ("sq", "Albanian"),
   ("am", "Amharic"),
   ("ar", "Arabic"),
   ("hy", "Armenian"),
   ("as", "Assamese"),
   ("ay", "Aymara"),
   ("az", "Azerbaijani"),
   ("bm", "Bambara"),
   ("eu", "Basque"),
   ("be", "Belarusian"),
   ("bn", "Bengali"),
   ("bho", "Bhojpuri"),
   ("bs", "Bosnian"),
   ("bg", "Bulgarian"),
   ("ca", "Catalan"),
   ("ceb", "Cebuano"),
   ("ny", "Chichewa"),
   ("zh-CN", "Chinese (Simplified)"),
   ("zh-TW", "Chinese (Traditional)"),
   ("co", "Corsican"),
   ("hr", "Croatian"),
   ("cs", "Czech"),
   ("da", "Danish"),
   ("dv", "Dhivehi"),
   ("doi", "Dogri"),
   ("nl", "Dutch"),
   ("en", "English"),
   ("eo", "Esperanto"),
   ("et", "Estonian"),
   ("ee", "Ewe"),
   ("tl", "Filipino"),
   ("tp", "Toki Pona"),
   ("sh", "Shavian"),
   ("fi", "Finnish"),
   ("fr", "French"),
   ("fy", "Frisian"),
   ("gl", "Galician"),
   ("ka", "Georgian"),
   ("de", "German"),
   ("el", "Greek"),
   ("gn", "Guarani"),
   ("gu", "Gujarati"),
   ("ht", "Haitian Creole"),
   ("ha", "Hausa"),
   ("haw", "Hawaiian"),
   ("iw", "Hebrew"),
   ("hi", "Hindi"),
   ("hmn", "Hmong"),
   ("hu", "Hungarian"),
   ("is", "Icelandic"),
   ("ig", "Igbo"),
   ("ilo", "Ilocano"),
   ("id", "Indonesian"),
   ("ga", "Irish"),
   ("it", "Italian"),
   ("ja", "Japanese"),
   ("jw", "Javanese"),
   ("kn", "Kannada"),
   ("kk", "Kazakh"),
   ("km", "Khmer"),
   ("rw", "Kinyarwanda"),
   ("gom", "Konkani"),
   ("ko", "Korean"),
   ("kri", "Krio"),
   ("ku", "Kurdish (Kurmanji)"),
   ("ckb", "Kurdish (Sorani)"),
   ("ky", "Kyrgyz"),
   ("lo", "Lao"),
   ("la", "Latin"),
   ("lv", "Latvian"),
   ("ln", "Lingala"),
   ("lt", "Lithuanian"),
   ("lg", "Luganda"),
   ("lb", "Luxembourgish"),
   ("mk", "Macedonian"),
   ("mai", "Maithili"),
   ("mg", "Malagasy"),
   ("ms", "Malay"),
   ("ml", "Malayalam"),
   ("mt", "Maltese"),
   ("mi", "Maori"),
   ("mr", "Marathi"),
   ("mni-Mtei", "Meiteilon (Manipuri)"),
   ("lus", "Mizo"),
   ("mn", "Mongolian"),
   ("my", "Myanmar (Burmese)"),
   ("ne", "Nepali"),
   ("no", "Norwegian"),
   ("or", "Odia (Oriya)"),
   ("om", "Oromo"),
   ("ps", "Pashto"),
   ("fa", "Persian"),
   ("pl", "Polish"),
   ("pt", "Portuguese"),
   ("pa", "Punjabi"),
   ("qu", "Quechua"),
   ("ro", "Romanian"),
   ("ru", "Russian"),
   ("sm", "Samoan"),
   ("sa", "Sanskrit"),
   ("gd", "Scots Gaelic"),
   ("nso", "Sepedi"),
   ("sr", "Serbian"),
   ("st", "Sesotho"),
   ("sn", "Shona"),
   ("sd", "Sindhi"),
   ("si", "Sinhala"),
   ("sk", "Slovak"),
   ("sl", "Slovenian"),
   ("so", "Somali"),
   ("es", "Spanish"),
   ("su", "Sundanese"),
   ("sw", "Swahili"),
   ("sv", "Swedish"),
   ("tg", "Tajik"),
   ("ta", "Tamil"),
   ("tt", "Tatar"),
   ("te", "Telugu"),
   ("th", "Thai"),
   ("ti", "Tigrinya"),
   ("ts", "Tsonga"),
   ("tr", "Turkish"),
   ("tk", "Turkmen"),
   ("ak", "Twi"),
   ("uk", "Ukrainian"),
   ("ur", "Urdu"),
   ("ug", "Uyghur"),
   ("uz", "Uzbek"),
   ("vi", "Vietnamese"),
   ("cy", "Welsh"),
   ("xh", "Xhosa"),
   ("yi", "Yiddish"),
   ("yo", "Yoruba"),
   ("zu", "Zulu"),
];

/// The original's line when Google fails, shown in place of a translation.
pub const FAILED: &str = "Translation failed due to an error.";

/// The original counts Toki Pona when at least half the words are in its list,
/// words being what `\s+` splits and matches being whole runs of `\w`
/// characters.
pub fn is_toki(text: &str) -> bool {
   let matched = text
      .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
      .filter(|run| TOKI_WORDS.binary_search(run).is_ok())
      .count();
   let mut words = 1;
   let mut space = false;
   for c in text.chars() {
      let now = c.is_whitespace();
      if now && !space {
         words += 1;
      }
      space = now;
   }
   #[expect(clippy::cast_precision_loss, reason = "word counts")]
   let enough = matched as f64 >= words as f64 * 0.5;
   enough
}

/// Sitelen Pona glyphs, in the private use block the font draws them from.
pub fn is_sitelen(text: &str) -> bool {
   text
      .chars()
      .any(|c| matches!(c as u32, 0xF1900..=0xF1988 | 0xF1990..=0xF199D | 0xF19A0..=0xF19A3))
}

pub fn is_shavian(text: &str) -> bool {
   text
      .chars()
      .any(|c| (0x10450..=0x1047F).contains(&(c as u32)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
   Toki,
   Shavian,
   Other,
}

pub fn script(text: &str, toki: bool, sitelen: bool, shavian: bool) -> Script {
   if (is_toki(text) || is_sitelen(text)) && (toki || sitelen) {
      Script::Toki
   } else if is_shavian(text) && shavian {
      Script::Shavian
   } else {
      Script::Other
   }
}

const PUNCTUATION: [char; 12] = ['"', '«', '»', ',', '!', '?', '.', '(', ')', '/', ';', ':'];

fn plain(c: char) -> char {
   if matches!(c, '«' | '»') { '"' } else { c }
}

/// Shavian back to English one word at a time, keeping punctuation at either
/// end.
pub fn shavian<'a>(text: &str, lookup: impl Fn(&str) -> Option<&'a str>) -> String {
   let mut out = String::new();
   let mut words: Vec<&str> = text.split(char::is_whitespace).collect();
   // `\s+` leaves no empty words between spaces, only one at either end.
   let last = words.len().saturating_sub(1);
   words = words
      .into_iter()
      .enumerate()
      .filter(|(index, word)| !word.is_empty() || *index == 0 || *index == last)
      .map(|(_, word)| word)
      .collect();
   for word in words {
      let mut word = word;
      let mut before = None;
      let mut after = None;
      if let Some(first) = word.chars().next().filter(|c| PUNCTUATION.contains(c)) {
         before = Some(plain(first));
         word = &word[first.len_utf8()..];
      }
      if let Some(end) = word.chars().next_back().filter(|c| PUNCTUATION.contains(c)) {
         after = Some(plain(end));
         word = &word[..word.len() - end.len_utf8()];
      }
      out.extend(before);
      out.push_str(lookup(word).unwrap_or(word));
      out.extend(after);
      out.push(' ');
   }
   out.trim().to_owned()
}

/// Sitelen Pona glyphs to Toki Pona words, spacing every character out first
/// and taking the longest key that fits at each point, as the original's
/// pattern does.
pub fn sitelen(text: &str, dictionary: &[(String, String)]) -> String {
   let spaced = text.chars().map(String::from).collect::<Vec<_>>().join(" ");
   let mut keys: Vec<&(String, String)> = dictionary
      .iter()
      .filter(|(key, _)| !key.is_empty())
      .collect();
   keys.sort_by_key(|(key, _)| std::cmp::Reverse(key.encode_utf16().count()));
   let mut out = String::new();
   let mut rest = spaced.as_str();
   while let Some(c) = rest.chars().next() {
      if let Some((key, value)) = keys.iter().find(|(key, _)| rest.starts_with(key.as_str())) {
         out.push_str(value);
         rest = &rest[key.len()..];
      } else {
         out.push(c);
         rest = &rest[c.len_utf8()..];
      }
   }
   out
}

/// `application/x-www-form-urlencoded`, as `URLSearchParams` writes it.
pub fn form(value: &str) -> String {
   let mut out = String::new();
   for byte in value.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
            out.push(byte as char)
         },
         b' ' => out.push('+'),
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

pub fn google_url(target: &str, text: &str) -> String {
   format!(
      concat!(
         "https://translate.googleapis.com/translate_a/single",
         "?client=gtx&sl=auto&tl={}&dt=t&dj=1&source=input&q={}",
      ),
      form(target),
      form(text)
   )
}

/// A language's name, else its code as given.
pub fn language(code: &str) -> &str {
   match code {
      "tp" => "Toki Pona",
      "sh" => "Shavian",
      _ => {
         LANGUAGES
            .iter()
            .find(|(key, _)| *key == code)
            .map_or(code, |(_, name)| name)
      },
   }
}

/// The line under a translated message.
pub fn line(text: &str, source: &str) -> String {
   format!("{text} (translated from {})", language(source))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sorted_words() {
      assert!(TOKI_WORDS.windows(2).all(|pair| pair[0] < pair[1]));
      assert_eq!(LANGUAGES[0], ("auto", "Detect language"));
   }

   #[test]
   fn detects() {
      assert!(is_toki("mi wile moku"));
      assert!(is_toki("toki pona li pona tawa mi"));
      assert!(!is_toki("hello there my friend"));
      assert!(is_toki("mi hello"));
      assert!(!is_toki(" mi hello there"));
      assert!(is_sitelen("\u{F1900}"));
      assert!(!is_sitelen("\u{F1989}"));
      assert!(is_shavian("\u{10450}"));
      assert_eq!(script("mi moku", false, false, true), Script::Other);
      assert_eq!(script("\u{10451}", true, true, true), Script::Shavian);
      assert_eq!(script("mi moku", true, false, false), Script::Toki);
   }

   #[test]
   fn shavian_words() {
      let lookup = |word: &str| {
         match word {
            "\u{10450}" => Some("hi"),
            _ => None,
         }
      };
      assert_eq!(shavian("«\u{10450}» x!", lookup), "\"hi\" x!");
      assert_eq!(shavian("«\u{10450}»,", lookup), "\"\u{10450}»,");
      assert_eq!(shavian("  \u{10450}  ", lookup), "hi");
   }

   #[test]
   fn sitelen_glyphs() {
      let dictionary = vec![
         ("\u{F1900}".to_owned(), "a".to_owned()),
         ("\u{F1900} \u{F1901}".to_owned(), "ab".to_owned()),
      ];
      assert_eq!(sitelen("\u{F1900}\u{F1901}\u{F1900}", &dictionary), "ab a");
   }

   #[test]
   fn urls_and_lines() {
      assert_eq!(form("a b&c/é"), "a+b%26c%2F%C3%A9");
      assert!(google_url("en", "hi").ends_with("tl=en&dt=t&dj=1&source=input&q=hi"));
      assert_eq!(line("hi", "fr"), "hi (translated from French)");
      assert_eq!(language("tp"), "Toki Pona");
      assert_eq!(language("xx"), "xx");
   }
}
