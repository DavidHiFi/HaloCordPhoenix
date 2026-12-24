//! AntiFilter's text changes, as in TestCord's plugin: lookalike letters, and a few
//! invisible-mark styles, with links, custom emoji and mentions left alone. Random
//! picks come from a caller seed (xorshift) so tests stay exact. The letter tables are
//! copied from the original's maps.

fn light(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "𝑎", 'b' => "𝑏", 'c' => "𝑐", 'd' => "𝑑", 'e' => "𝑒", 'f' => "𝑓", 'g' => "𝑔", 'h' => "ℎ", 'i' => "𝑖", 'j' => "𝑗", 'k' => "𝑘", 'l' => "𝑙", 'm' => "𝑚", 'n' => "𝑛", 'o' => "𝑜", 'p' => "𝑝", 'q' => "𝑞", 'r' => "𝑟", 's' => "𝑠", 't' => "𝑡", 'u' => "𝑢", 'v' => "𝑣", 'w' => "𝑤", 'x' => "𝑥", 'y' => "𝑦", 'z' => "𝑧", 'A' => "𝐴", 'B' => "𝐵", 'C' => "𝐶", 'D' => "𝐷", 'E' => "𝐸", 'F' => "𝐹", 'G' => "𝐺", 'H' => "𝐻", 'I' => "𝐼", 'J' => "𝐽", 'K' => "𝐾", 'L' => "𝐿", 'M' => "𝑀", 'N' => "𝑁", 'O' => "𝑂", 'P' => "𝑃", 'Q' => "𝑄", 'R' => "𝑅", 'S' => "𝑆", 'T' => "𝑇", 'U' => "𝑈", 'V' => "𝑉", 'W' => "𝑊", 'X' => "𝑋", 'Y' => "𝑌", 'Z' => "𝑍",
      _ => return None,
   })
}

fn middle(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "а", 'b' => "ƅ", 'c' => "с", 'd' => "ԁ", 'e' => "е", 'f' => "ƒ", 'g' => "ɡ", 'h' => "һ", 'i' => "і", 'j' => "ј", 'k' => "κ", 'l' => "ӏ", 'm' => "м", 'n' => "ո", 'o' => "ο", 'p' => "р", 'q' => "ԛ", 'r' => "г", 's' => "ѕ", 't' => "т", 'u' => "υ", 'v' => "ν", 'w' => "ш", 'x' => "х", 'y' => "у", 'A' => "А", 'B' => "Β", 'C' => "С", 'D' => "D", 'E' => "Ε", 'F' => "F", 'G' => "G", 'H' => "Η", 'I' => "Ι", 'J' => "Ј", 'K' => "Κ", 'L' => "L", 'M' => "Μ", 'N' => "Ν", 'O' => "Ο", 'P' => "Ρ", 'Q' => "Q", 'R' => "R", 'S' => "Ѕ", 'T' => "Τ", 'U' => "U", 'V' => "V", 'W' => "W", 'X' => "Χ", 'Y' => "Υ", 'Z' => "Ζ",
      _ => return None,
   })
}

fn extended(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "а", 'b' => "ƅ", 'c' => "с", 'd' => "ԁ", 'e' => "е", 'f' => "ƒ", 'g' => "ɡ", 'h' => "һ", 'i' => "і", 'j' => "ј", 'k' => "κ", 'l' => "ӏ", 'm' => "м", 'n' => "ո", 'o' => "ο", 'p' => "р", 'q' => "ԛ", 'r' => "г", 's' => "ѕ", 't' => "т", 'u' => "υ", 'v' => "ν", 'w' => "ш", 'x' => "х", 'y' => "у", 'A' => "А", 'B' => "Β", 'C' => "С", 'E' => "Ε", 'F' => "F", 'G' => "G", 'H' => "Η", 'I' => "Ι", 'J' => "Ј", 'K' => "Κ", 'L' => "L", 'M' => "Μ", 'N' => "Ν", 'O' => "Ο", 'P' => "Ρ", 'R' => "R", 'S' => "Ѕ", 'T' => "Τ", 'U' => "U", 'V' => "V", 'W' => "W", 'X' => "Χ", 'Y' => "Υ",
      _ => return None,
   })
}

fn fraktur(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "𝔞", 'b' => "𝔟", 'c' => "𝔠", 'd' => "𝔡", 'e' => "𝔢", 'f' => "𝔣", 'g' => "𝔤", 'h' => "𝔥", 'i' => "𝔦", 'j' => "𝔧", 'k' => "𝔨", 'l' => "𝔩", 'm' => "𝔪", 'n' => "𝔫", 'o' => "𝔬", 'p' => "𝔭", 'q' => "𝔮", 'r' => "𝔯", 's' => "𝔰", 't' => "𝔱", 'u' => "𝔲", 'v' => "𝔳", 'w' => "𝔴", 'x' => "𝔵", 'y' => "𝔶", 'z' => "𝔷", 'A' => "𝔄", 'B' => "𝔅", 'C' => "ℭ", 'D' => "𝔇", 'E' => "𝔈", 'F' => "𝔉", 'G' => "𝔊", 'H' => "ℌ", 'I' => "ℑ", 'J' => "𝔍", 'K' => "𝔎", 'L' => "𝔏", 'M' => "𝔐", 'N' => "𝔑", 'O' => "𝔒", 'P' => "𝔓", 'Q' => "𝔔", 'R' => "ℜ", 'S' => "𝔖", 'T' => "𝔗", 'U' => "𝔘", 'V' => "𝔙", 'W' => "𝔚", 'X' => "𝔛", 'Y' => "𝔜", 'Z' => "ℤ",
      _ => return None,
   })
}

fn squared(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "🅰", 'b' => "🅱", 'c' => "🅲", 'd' => "🅳", 'e' => "🅴", 'f' => "🅵", 'g' => "🅶", 'h' => "🅷", 'i' => "🅸", 'j' => "🅹", 'k' => "🅺", 'l' => "🅻", 'm' => "🅼", 'n' => "🅽", 'o' => "🅾", 'p' => "🅿", 'q' => "🆀", 'r' => "🆁", 's' => "🆂", 't' => "🆃", 'u' => "🆄", 'v' => "🆅", 'w' => "🆆", 'x' => "🆇", 'y' => "🆈", 'z' => "🆉", 'A' => "🅰", 'B' => "🅱", 'C' => "🅲", 'D' => "🅳", 'E' => "🅴", 'F' => "🅵", 'G' => "🅶", 'H' => "🅷", 'I' => "🅸", 'J' => "🅹", 'K' => "🅺", 'L' => "🅻", 'M' => "🅼", 'N' => "🅽", 'O' => "🅾", 'P' => "🅿", 'Q' => "🆀", 'R' => "🆁", 'S' => "🆂", 'T' => "🆃", 'U' => "🆄", 'V' => "🆅", 'W' => "🆆", 'X' => "🆇", 'Y' => "🆈", 'Z' => "🆉",
      _ => return None,
   })
}

fn circled(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "ⓐ", 'b' => "ⓑ", 'c' => "ⓒ", 'd' => "ⓓ", 'e' => "ⓔ", 'f' => "ⓕ", 'g' => "ⓖ", 'h' => "ⓗ", 'i' => "ⓘ", 'j' => "ⓙ", 'k' => "ⓚ", 'l' => "ⓛ", 'm' => "ⓜ", 'n' => "ⓝ", 'o' => "ⓞ", 'p' => "ⓟ", 'q' => "ⓠ", 'r' => "ⓡ", 's' => "ⓢ", 't' => "ⓣ", 'u' => "ⓤ", 'v' => "ⓥ", 'w' => "ⓦ", 'x' => "ⓧ", 'y' => "ⓨ", 'z' => "ⓩ", 'A' => "Ⓐ", 'B' => "Ⓑ", 'C' => "Ⓒ", 'D' => "Ⓓ", 'E' => "Ⓔ", 'F' => "Ⓕ", 'G' => "Ⓖ", 'H' => "Ⓗ", 'I' => "Ⓘ", 'J' => "Ⓙ", 'K' => "Ⓚ", 'L' => "Ⓛ", 'M' => "Ⓜ", 'N' => "Ⓝ", 'O' => "Ⓞ", 'P' => "Ⓟ", 'Q' => "Ⓠ", 'R' => "Ⓡ", 'S' => "Ⓢ", 'T' => "Ⓣ", 'U' => "Ⓤ", 'V' => "Ⓥ", 'W' => "Ⓦ", 'X' => "Ⓧ", 'Y' => "Ⓨ", 'Z' => "Ⓩ",
      _ => return None,
   })
}

fn bold_italic(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "𝙖", 'b' => "𝙗", 'c' => "𝙘", 'd' => "𝙙", 'e' => "𝙚", 'f' => "𝙛", 'g' => "𝙜", 'h' => "𝙝", 'i' => "𝙞", 'j' => "𝙟", 'k' => "𝙠", 'l' => "𝙡", 'm' => "𝙢", 'n' => "𝙣", 'o' => "𝙤", 'p' => "𝙥", 'q' => "𝙦", 'r' => "𝙧", 's' => "𝙨", 't' => "𝙩", 'u' => "𝙪", 'v' => "𝙫", 'w' => "𝙬", 'x' => "𝙭", 'y' => "𝙮", 'z' => "𝙯", 'A' => "𝘼", 'B' => "𝘽", 'C' => "𝘾", 'D' => "𝘿", 'E' => "𝙀", 'F' => "𝙁", 'G' => "𝙂", 'H' => "𝙃", 'I' => "𝙄", 'J' => "𝙅", 'K' => "𝙆", 'L' => "𝙇", 'M' => "𝙈", 'N' => "𝙉", 'O' => "𝙊", 'P' => "𝙋", 'Q' => "𝙌", 'R' => "𝙍", 'S' => "𝙎", 'T' => "𝙏", 'U' => "𝙐", 'V' => "𝙑", 'W' => "𝙒", 'X' => "𝙓", 'Y' => "𝙔", 'Z' => "𝙕",
      _ => return None,
   })
}

fn custom1(letter: char) -> Option<&'static str> {
   Some(match letter {
      'Q' => "Q", 'W' => "Щ", 'E' => "Σ", 'R' => "Я", 'T' => "Ƭ", 'Y' => "Y", 'U' => "Ц", 'I' => "I", 'O' => "Ө", 'P' => "P", 'L' => "ᄂ", 'K' => "K", 'J' => "J", 'H' => "Ή", 'G' => "G", 'F' => "F", 'D' => "Ƨ", 'S' => "Λ", 'A' => "A", 'Z' => "Z", 'X' => "X", 'C' => "ᄃ", 'V' => "V", 'B' => "B", 'N' => "П", 'M' => "M", 'q' => "q", 'w' => "w", 'e' => "e", 'r' => "r", 't' => "t", 'y' => "y", 'u' => "u", 'i' => "i", 'o' => "o", 'p' => "p", 'l' => "l", 'k' => "k", 'j' => "j", 'h' => "h", 'g' => "g", 'f' => "f", 'd' => "d", 's' => "s", 'a' => "a", 'z' => "z", 'x' => "x", 'c' => "c", 'v' => "v", 'b' => "b", 'n' => "n", 'm' => "m",
      _ => return None,
   })
}

fn custom2(letter: char) -> Option<&'static str> {
   Some(match letter {
      'Q' => "Q", 'W' => "₩", 'E' => "Ɇ", 'R' => "Ɽ", 'T' => "₮", 'Y' => "Ɏ", 'U' => "Ʉ", 'I' => "ł", 'O' => "Ø", 'P' => "₱", 'L' => "Ⱡ", 'K' => "₭", 'J' => "J", 'H' => "Ⱨ", 'G' => "₲", 'F' => "₣", 'D' => "Đ", 'S' => "₴", 'A' => "₳", 'Z' => "Ⱬ", 'X' => "Ӿ", 'C' => "₵", 'V' => "V", 'B' => "฿", 'N' => "₦", 'M' => "₥", 'q' => "q", 'w' => "w", 'e' => "e", 'r' => "r", 't' => "t", 'y' => "y", 'u' => "u", 'i' => "i", 'o' => "o", 'p' => "p", 'l' => "l", 'k' => "k", 'j' => "j", 'h' => "h", 'g' => "g", 'f' => "f", 'd' => "d", 's' => "s", 'a' => "a", 'z' => "z", 'x' => "x", 'c' => "c", 'v' => "v", 'b' => "b", 'n' => "n", 'm' => "m",
      _ => return None,
   })
}

fn custom3(letter: char) -> Option<&'static str> {
   Some(match letter {
      'Q' => "Ɋ", 'W' => "山", 'E' => "乇", 'R' => "尺", 'T' => "ㄒ", 'Y' => "ㄚ", 'U' => "ㄩ", 'I' => "丨", 'O' => "卩", 'P' => "卩", 'L' => "ㄥ", 'K' => "Ҝ", 'J' => "ﾌ", 'H' => "卄", 'G' => "Ꮆ", 'F' => "千", 'D' => "ᗪ", 'S' => "丂", 'A' => "卂", 'Z' => "乙", 'X' => "乂", 'C' => "匚", 'V' => "ᐯ", 'B' => "乃", 'N' => "几", 'M' => "爪", 'q' => "q", 'w' => "w", 'e' => "e", 'r' => "r", 't' => "t", 'y' => "y", 'u' => "u", 'i' => "i", 'o' => "o", 'p' => "p", 'l' => "l", 'k' => "k", 'j' => "j", 'h' => "h", 'g' => "g", 'f' => "f", 'd' => "d", 's' => "s", 'a' => "a", 'z' => "z", 'x' => "x", 'c' => "c", 'v' => "v", 'b' => "b", 'n' => "n", 'm' => "m",
      _ => return None,
   })
}

fn full_width(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "ａ", 'b' => "ｂ", 'c' => "ｃ", 'd' => "ｄ", 'e' => "ｅ", 'f' => "ｆ", 'g' => "ｇ", 'h' => "ｈ", 'i' => "ｉ", 'j' => "ｊ", 'k' => "ｋ", 'l' => "ｌ", 'm' => "ｍ", 'n' => "ｎ", 'o' => "ｏ", 'p' => "ｐ", 'q' => "ｑ", 'r' => "ｒ", 's' => "ｓ", 't' => "ｔ", 'u' => "ｕ", 'v' => "ｖ", 'w' => "ｗ", 'x' => "ｘ", 'y' => "ｙ", 'z' => "ｚ", 'A' => "Ａ", 'B' => "Ｂ", 'C' => "Ｃ", 'D' => "Ｄ", 'E' => "Ｅ", 'F' => "Ｆ", 'G' => "Ｇ", 'H' => "Ｈ", 'I' => "Ｉ", 'J' => "Ｊ", 'K' => "Ｋ", 'L' => "Ｌ", 'M' => "Ｍ", 'N' => "Ｎ", 'O' => "Ｏ", 'P' => "Ｐ", 'Q' => "Ｑ", 'R' => "Ｒ", 'S' => "Ｓ", 'T' => "Ｔ", 'U' => "Ｕ", 'V' => "Ｖ", 'W' => "Ｗ", 'X' => "Ｘ", 'Y' => "Ｙ", 'Z' => "Ｚ",
      _ => return None,
   })
}

fn strikethrough(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "a\u{336}", 'b' => "b\u{336}", 'c' => "c\u{336}", 'd' => "d\u{336}", 'e' => "e\u{336}", 'f' => "f\u{336}", 'g' => "g\u{336}", 'h' => "h\u{336}", 'i' => "i\u{336}", 'j' => "j\u{336}", 'k' => "k\u{336}", 'l' => "l\u{336}", 'm' => "m\u{336}", 'n' => "n\u{336}", 'o' => "o\u{336}", 'p' => "p\u{336}", 'q' => "q\u{336}", 'r' => "r\u{336}", 's' => "s\u{336}", 't' => "t\u{336}", 'u' => "u\u{336}", 'v' => "v\u{336}", 'w' => "w\u{336}", 'x' => "x\u{336}", 'y' => "y\u{336}", 'z' => "z\u{336}", 'A' => "A\u{336}", 'B' => "B\u{336}", 'C' => "C\u{336}", 'D' => "D\u{336}", 'E' => "E\u{336}", 'F' => "F\u{336}", 'G' => "G\u{336}", 'H' => "H\u{336}", 'I' => "I\u{336}", 'J' => "J\u{336}", 'K' => "K\u{336}", 'L' => "L\u{336}", 'M' => "M\u{336}", 'N' => "N\u{336}", 'O' => "O\u{336}", 'P' => "P\u{336}", 'Q' => "Q\u{336}", 'R' => "R\u{336}", 'S' => "S\u{336}", 'T' => "T\u{336}", 'U' => "U\u{336}", 'V' => "V\u{336}", 'W' => "W\u{336}", 'X' => "X\u{336}", 'Y' => "Y\u{336}", 'Z' => "Z\u{336}",
      _ => return None,
   })
}

fn invisible_separator(letter: char) -> Option<&'static str> {
   Some(match letter {
      'a' => "a\u{2060}", 'b' => "b\u{2060}", 'c' => "c\u{2060}", 'd' => "d\u{2060}", 'e' => "e\u{2060}", 'f' => "f\u{2060}", 'g' => "g\u{2060}", 'h' => "h\u{2060}", 'i' => "i\u{2060}", 'j' => "j\u{2060}", 'k' => "k\u{2060}", 'l' => "l\u{2060}", 'm' => "m\u{2060}", 'n' => "n\u{2060}", 'o' => "o\u{2060}", 'p' => "p\u{2060}", 'q' => "q\u{2060}", 'r' => "r\u{2060}", 's' => "s\u{2060}", 't' => "t\u{2060}", 'u' => "u\u{2060}", 'v' => "v\u{2060}", 'w' => "w\u{2060}", 'x' => "x\u{2060}", 'y' => "y\u{2060}", 'z' => "z\u{2060}", 'A' => "A\u{2060}", 'B' => "B\u{2060}", 'C' => "C\u{2060}", 'D' => "D\u{2060}", 'E' => "E\u{2060}", 'F' => "F\u{2060}", 'G' => "G\u{2060}", 'H' => "H\u{2060}", 'I' => "I\u{2060}", 'J' => "J\u{2060}", 'K' => "K\u{2060}", 'L' => "L\u{2060}", 'M' => "M\u{2060}", 'N' => "N\u{2060}", 'O' => "O\u{2060}", 'P' => "P\u{2060}", 'Q' => "Q\u{2060}", 'R' => "R\u{2060}", 'S' => "S\u{2060}", 'T' => "T\u{2060}", 'U' => "U\u{2060}", 'V' => "V\u{2060}", 'W' => "W\u{2060}", 'X' => "X\u{2060}", 'Y' => "Y\u{2060}", 'Z' => "Z\u{2060}",
      _ => return None,
   })
}

fn undetected(letter: char) -> Option<&'static str> {
   Some(match letter {
      'q' => "q\u{2060}", 'w' => "w\u{2060}", 'е' => "е\u{2060}", 'r' => "r\u{2060}", 'т' => "т\u{2060}", 'у' => "у\u{2060}", 'ц' => "ц\u{2060}", 'і' => "і\u{2060}", 'о' => "о\u{2060}", 'р' => "р\u{2060}", 'l' => "l\u{2060}", 'к' => "к\u{2060}", 'ј' => "ј\u{2060}", 'н' => "н\u{2060}", 'g' => "g\u{2060}", 'f' => "f\u{2060}", 'd' => "d\u{2060}", 'ѕ' => "ѕ\u{2060}", 'а' => "а\u{2060}", 'ᴢ' => "ᴢ\u{2060}", 'х' => "х\u{2060}", 'с' => "с\u{2060}", 'v' => "v\u{2060}", 'Ь' => "Ь\u{2060}", 'п' => "п\u{2060}", 'м' => "м\u{2060}",
      _ => return None,
   })
}

/// Invisible characters the original sprinkles into words.
const ZERO_WIDTH: &[char] = &[
   '\u{200B}', '\u{200C}', '\u{200D}', '\u{202C}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}',
   '\u{2069}', '\u{206A}', '\u{206B}', '\u{206C}', '\u{206D}', '\u{206E}', '\u{206F}', '\u{FE00}', '\u{FE01}',
   '\u{FE02}', '\u{FE03}', '\u{FE04}', '\u{FE05}', '\u{FE06}', '\u{FE07}', '\u{FE08}', '\u{FE09}', '\u{FE0A}',
   '\u{FE0B}', '\u{FE0C}', '\u{FE0D}', '\u{FE0E}', '\u{FE0F}', '\u{FEFF}',
];

/// The first three zalgo marks the extended style can add.
const ZALGO: &[&str] = &["", "\u{0300}", "\u{0301}"];

/// How a message is rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
   ZeroWidth,
   Light,
   Middle,
   Extended,
   Tryhard,
   FinalBoss,
   Fraktur,
   Squared,
   Circled,
   BoldItalic,
   Custom1,
   Custom2,
   Custom3,
   FullWidth,
   Strikethrough,
   InvisibleSeparator,
   Undetected,
}

fn next_random(state: &mut u64) -> u64 {
   let mut x = *state;
   if x == 0 {
      x = 0x9E37_79B9_7F4A_7C15;
   }
   x ^= x << 13;
   x ^= x >> 7;
   x ^= x << 17;
   *state = x;
   x
}

fn below(state: &mut u64, bound: usize) -> usize {
   if bound == 0 {
      return 0;
   }
   (next_random(state) % bound as u64) as usize
}

fn zero_width(state: &mut u64) -> char {
   ZERO_WIDTH[below(state, ZERO_WIDTH.len())]
}

fn table_for(mode: Mode) -> Option<fn(char) -> Option<&'static str>> {
   Some(match mode {
      Mode::Light => light,
      Mode::Middle => middle,
      Mode::Extended => extended,
      Mode::Fraktur => fraktur,
      Mode::Squared => squared,
      Mode::Circled => circled,
      Mode::BoldItalic => bold_italic,
      Mode::Custom1 => custom1,
      Mode::Custom2 => custom2,
      Mode::Custom3 => custom3,
      Mode::FullWidth => full_width,
      Mode::Strikethrough => strikethrough,
      Mode::InvisibleSeparator => invisible_separator,
      Mode::Undetected => undetected,
      Mode::ZeroWidth | Mode::Tryhard | Mode::FinalBoss => return None,
   })
}

fn map_with(text: &str, table: fn(char) -> Option<&'static str>) -> String {
   text
      .chars()
      .map(|letter| table(letter).map(ToOwned::to_owned).unwrap_or_else(|| letter.to_string()))
      .collect()
}

fn map_extended(text: &str, state: &mut u64) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      if let Some(spelled) = extended(letter) {
         out.push_str(spelled);
      } else if letter.is_ascii_alphanumeric() {
         out.push(letter);
         out.push_str(ZALGO[below(state, ZALGO.len())]);
      } else {
         out.push(letter);
      }
   }
   out
}

/// One random invisible mark after the first place in the word that its letter shows,
/// like the original's string replace. Short words keep as they are.
fn map_zero_width(text: &str, state: &mut u64) -> String {
   let mut out = String::new();
   for word in text.split(' ') {
      let letters: Vec<char> = word.chars().collect();
      let spots: Vec<usize> = letters
         .iter()
         .enumerate()
         .filter(|(_, letter)| letter.is_ascii_alphabetic())
         .map(|(index, _)| index)
         .collect();
      if letters.len() < 2 || spots.is_empty() {
         out.push_str(word);
         out.push(' ');
         continue;
      }
      let chosen = letters[spots[below(state, spots.len())]];
      let mark = zero_width(state);
      let mut done = false;
      for letter in &letters {
         out.push(*letter);
         if !done && *letter == chosen {
            out.push(mark);
            done = true;
         }
      }
      out.push(' ');
   }
   out.trim().to_owned()
}

fn split_words(text: &str) -> Vec<String> {
   let mut parts: Vec<String> = Vec::new();
   let mut current = String::new();
   let mut current_space: Option<bool> = None;
   for letter in text.chars() {
      let space = letter.is_whitespace();
      if current_space == Some(space) || current_space.is_none() {
         current.push(letter);
      } else {
         parts.push(std::mem::take(&mut current));
         current.push(letter);
      }
      current_space = Some(space);
   }
   if !current.is_empty() {
      parts.push(current);
   }
   parts
}

fn map_tryhard(text: &str, state: &mut u64) -> String {
   let mut out = String::new();
   for part in split_words(text) {
      if part.chars().all(|letter| letter.is_whitespace()) {
         out.push_str(&part);
         continue;
      }
      let letters: Vec<char> = part.chars().collect();
      let mut spots: Vec<usize> = letters
         .iter()
         .enumerate()
         .filter(|(_, letter)| letter.is_ascii_alphanumeric())
         .map(|(index, _)| index)
         .collect();
      if spots.len() < 2 {
         out.push_str(&part);
         continue;
      }
      let count = 1 + below(state, spots.len().min(12));
      for at in (1..spots.len()).rev() {
         let other = below(state, at + 1);
         spots.swap(at, other);
      }
      let mut chosen: Vec<usize> = spots[..count].to_vec();
      chosen.sort_unstable();
      let mut last = 0;
      for pos in chosen {
         out.extend(&letters[last..pos]);
         let marks = 2 + below(state, 5);
         for _ in 0..marks {
            out.push(zero_width(state));
         }
         out.push(letters[pos]);
         last = pos + 1;
      }
      out.extend(&letters[last..]);
   }
   out
}

fn map_final_boss(text: &str, state: &mut u64) -> String {
   let mut out = String::new();
   for part in split_words(text) {
      if part.chars().all(|letter| letter.is_whitespace()) {
         out.push_str(&part);
      } else {
         for letter in part.chars() {
            out.push(letter);
            out.push(zero_width(state));
         }
      }
   }
   out
}

fn transform_segment(text: &str, mode: Mode, state: &mut u64) -> String {
   match mode {
      Mode::ZeroWidth => map_zero_width(text, state),
      Mode::Tryhard => map_tryhard(text, state),
      Mode::FinalBoss => map_final_boss(text, state),
      Mode::Extended => map_extended(text, state),
      other => match table_for(other) {
         Some(table) => map_with(text, table),
         None => text.to_owned(),
      },
   }
}

/// The end of a protected span starting at `at` (a byte index on a char edge), if one starts there:
/// a link, a custom emoji, or a mention, which the original sends exactly as typed.
fn protected_end(letters: &[char], at: usize) -> Option<usize> {
   let rest: String = letters[at..].iter().take(24).collect();
   let lower = rest.to_lowercase();
   for scheme in ["https://", "http://"] {
      if lower.starts_with(scheme) {
         let mut end = at + scheme.chars().count();
         while end < letters.len() && !letters[end].is_whitespace() && letters[end] != '<' {
            end += 1;
         }
         return Some(end);
      }
   }
   if letters[at] != '<' {
      return None;
   }
   let mut index = at + 1;
   if letters.get(index) == Some(&'@') {
      index += 1;
      if letters.get(index) == Some(&'!') {
         index += 1;
      }
      let digits = index;
      while letters.get(index).is_some_and(|letter| letter.is_ascii_digit()) {
         index += 1;
      }
      if index > digits && letters.get(index) == Some(&'>') {
         return Some(index + 1);
      }
      return None;
   }
   if letters.get(index) == Some(&'#') {
      index += 1;
      let digits = index;
      while letters.get(index).is_some_and(|letter| letter.is_ascii_digit()) {
         index += 1;
      }
      if index > digits && letters.get(index) == Some(&'>') {
         return Some(index + 1);
      }
      return None;
   }
   if letters.get(index) == Some(&'a') {
      index += 1;
   }
   if letters.get(index) != Some(&':') {
      return None;
   }
   index += 1;
   let name = index;
   while letters.get(index).is_some_and(|letter| letter.is_ascii_alphanumeric() || *letter == '_') {
      index += 1;
   }
   if index == name || letters.get(index) != Some(&':') {
      return None;
   }
   index += 1;
   let digits = index;
   while letters.get(index).is_some_and(|letter| letter.is_ascii_digit()) {
      index += 1;
   }
   if index > digits && letters.get(index) == Some(&'>') {
      return Some(index + 1);
   }
   None
}

/// Rewrites a message in `mode`, leaving links, custom emoji and mentions untouched.
#[must_use]
pub fn transform(text: &str, mode: Mode, seed: u64) -> String {
   let letters: Vec<char> = text.chars().collect();
   let mut state = seed;
   let mut out = String::new();
   let mut segment = String::new();
   let mut at = 0;
   while at < letters.len() {
      if let Some(end) = protected_end(&letters, at) {
         out.push_str(&transform_segment(&segment, mode, &mut state));
         segment.clear();
         out.extend(&letters[at..end]);
         at = end;
      } else {
         segment.push(letters[at]);
         at += 1;
      }
   }
   out.push_str(&transform_segment(&segment, mode, &mut state));
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lookalike_tables() {
      assert_eq!(transform("abc", Mode::Light, 1), "𝑎𝑏𝑐");
      assert_eq!(transform("Ab1!", Mode::FullWidth, 1), "Ａｂ1!");
      assert_eq!(transform("ea", Mode::Middle, 1), "еа");
      assert_eq!(transform("aA", Mode::Circled, 1), "ⓐⒶ");
   }

   #[test]
   fn protected_spans_stay() {
      assert_eq!(
         transform("go https://example.com/x now", Mode::Light, 1),
         "𝑔𝑜 https://example.com/x 𝑛𝑜𝑤"
      );
      assert_eq!(
         transform("hi <@123> and <:wave:456>", Mode::Circled, 1),
         "ⓗⓘ <@123> ⓐⓝⓓ <:wave:456>"
      );
      assert_eq!(transform("<#99> ok", Mode::Squared, 1), "<#99> 🅾🅺");
   }

   #[test]
   fn invisible_styles_only_add_marks() {
      let plain = |text: &str| -> String {
         text.chars().filter(|letter| !ZERO_WIDTH.contains(letter)).collect()
      };
      let zero = transform("hello brave world", Mode::ZeroWidth, 42);
      assert_eq!(plain(&zero), "hello brave world");
      assert!(zero.chars().count() > "hello brave world".chars().count());
      let boss = transform("hi yo", Mode::FinalBoss, 42);
      assert_eq!(plain(&boss), "hi yo");
      let hard = transform("hello brave world", Mode::Tryhard, 42);
      assert_eq!(plain(&hard), "hello brave world");
      assert_ne!(boss, hard);
   }

   #[test]
   fn same_seed_same_result() {
      assert_eq!(
         transform("hello brave world", Mode::Tryhard, 7),
         transform("hello brave world", Mode::Tryhard, 7)
      );
      assert_eq!(
         transform("one two three four", Mode::ZeroWidth, 99),
         transform("one two three four", Mode::ZeroWidth, 99)
      );
   }
}
