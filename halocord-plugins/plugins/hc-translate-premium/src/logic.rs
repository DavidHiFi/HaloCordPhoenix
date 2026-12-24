//! The languages, the tracked list and the Google Translate address, kept free of the SDK.

/// Every language Google Translate takes, in the order the picker lists them.
pub const LANGUAGES: &[(&str, &str)] = &[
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
   ("ko", "Korean"),
   ("kri", "Krio"),
   ("ku", "Kurdish"),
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
   ("mn", "Mongolian"),
   ("my", "Myanmar"),
   ("ne", "Nepali"),
   ("no", "Norwegian"),
   ("or", "Odia"),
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

/// The name of a language, or its code when it is not one Google lists.
pub fn language(code: &str) -> &str {
   LANGUAGES
      .iter()
      .find(|(known, _)| *known == code)
      .map_or(code, |(_, name)| *name)
}

/// The people in the comma-separated setting, in order, without repeats.
pub fn tracked(setting: &str) -> Vec<u64> {
   let mut out = Vec::new();
   for id in setting.split(',').filter_map(|part| part.trim().parse::<u64>().ok()) {
      if !out.contains(&id) {
         out.push(id);
      }
   }
   out
}

/// Both lists as one, without repeats: the people picked from the menu used to be kept apart.
pub fn joined(setting: &str, older: &str) -> String {
   let ids: Vec<String> = tracked(&format!("{setting},{older}"))
      .iter()
      .map(u64::to_string)
      .collect();
   ids.join(",")
}

/// The setting with `id` added or taken out, and whether it is now in.
pub fn toggle(setting: &str, id: u64) -> (String, bool) {
   let mut ids = tracked(setting);
   let now_in = if let Some(at) = ids.iter().position(|known| *known == id) {
      ids.remove(at);
      false
   } else {
      ids.push(id);
      true
   };
   (ids.iter().map(u64::to_string).collect::<Vec<_>>().join(","), now_in)
}

pub fn url_encode(value: &str) -> String {
   let mut out = String::new();
   for byte in value.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            out.push(char::from(byte));
         },
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// Google's keyless web endpoint, the one the translate.google.com widget uses.
pub fn google_url(target: &str, text: &str) -> String {
   format!(
      "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
      url_encode(target),
      url_encode(text)
   )
}

pub fn target_or_default(setting: &str) -> String {
   let code = setting.trim();
   if code.is_empty() { "en".to_owned() } else { code.to_owned() }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tracks_people() {
      assert_eq!(tracked(" 5, x,7,5 "), vec![5, 7]);
      assert_eq!(toggle("5,7", 9), ("5,7,9".to_owned(), true));
      assert_eq!(toggle("5,7", 5), ("7".to_owned(), false));
      assert_eq!(toggle("", 3), ("3".to_owned(), true));
   }

   #[test]
   fn builds_urls_and_checks() {
      assert_eq!(url_encode("a b&ü"), "a%20b%26%C3%BC");
      assert!(google_url("de", "hi there").ends_with("tl=de&dt=t&q=hi%20there"));
      assert_eq!(language("zh-CN"), "Chinese (Simplified)");
      assert_eq!(language("xx"), "xx");
      assert_eq!(joined("5,7", "7, 9"), "5,7,9");
      assert_eq!(joined("", ""), "");
      assert_eq!(target_or_default(" "), "en");
   }
}
