//! The masked link FakeUrl sends, with no Sunbird calls, so it tests on the host.

/// Zero-width and variation characters slipped between the shown text's letters, so Discord
/// draws the text as a link label rather than as a second URL.
const INVISIBLES: [char; 31] = [
   '\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}',
   '\u{2064}', '\u{206A}', '\u{206B}', '\u{206C}', '\u{206D}', '\u{206E}', '\u{206F}', '\u{FE00}',
   '\u{FE01}', '\u{FE02}', '\u{FE03}', '\u{FE04}', '\u{FE05}', '\u{FE06}', '\u{FE07}', '\u{FE08}',
   '\u{FE09}', '\u{FE0A}', '\u{FE0B}', '\u{FE0C}', '\u{FE0D}', '\u{FE0E}', '\u{FE0F}',
];

/// A small xorshift, since the plugin has no random source but the clock.
fn next(seed: &mut u64) -> u64 {
   *seed ^= *seed << 13;
   *seed ^= *seed >> 7;
   *seed ^= *seed << 17;
   *seed
}

/// `text` with an invisible character after each letter, picked from `seed`.
#[must_use]
pub fn spoof(text: &str, seed: u64) -> String {
   let mut seed = seed | 1;
   let mut out = String::with_capacity(text.len() * 4);
   for c in text.chars() {
      out.push(c);
      #[expect(clippy::cast_possible_truncation, reason = "the modulo keeps it under 32")]
      let pick = (next(&mut seed) % INVISIBLES.len() as u64) as usize;
      out.push(INVISIBLES[pick]);
   }
   out
}

/// The real link with any `<` `>` Discord's no-embed form puts round it taken off.
#[must_use]
pub fn bare(link: &str) -> &str {
   let link = link.trim();
   link.strip_prefix('<').and_then(|rest| rest.strip_suffix('>')).unwrap_or(link)
}

/// The markdown for a link showing `shown` that opens `real`, or `None` when either is empty.
#[must_use]
pub fn masked(shown: &str, real: &str, hide_embed: bool, seed: u64) -> Option<String> {
   let shown = shown.trim();
   let real = bare(real);
   if shown.is_empty() || real.is_empty() {
      return None;
   }
   let label = spoof(shown, seed);
   let target = if hide_embed { format!("<{real}>") } else { real.to_owned() };
   Some(format!("[{label}]({target})"))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn visible(text: &str) -> String {
      text.chars().filter(|c| !INVISIBLES.contains(c)).collect()
   }

   #[test]
   fn spoof_keeps_the_letters() {
      let out = spoof("discord.com", 42);
      assert_eq!(visible(&out), "discord.com");
      assert_eq!(out.chars().count(), 22);
   }

   #[test]
   fn spoof_is_steady_for_a_seed() {
      assert_eq!(spoof("abc", 9), spoof("abc", 9));
      assert_eq!(spoof("abc", 0).chars().count(), 6);
   }

   #[test]
   fn builds_the_link() {
      let shown = masked("Click", "https://a.example", false, 1).unwrap_or_default();
      assert_eq!(visible(&shown), "[Click](https://a.example)");
      let hidden = masked(" Click ", "<https://a.example>", true, 1).unwrap_or_default();
      assert_eq!(visible(&hidden), "[Click](<https://a.example>)");
   }

   #[test]
   fn spoofed_link_reads_the_same() {
      let link = masked("x.com", "https://a.example", false, 3).unwrap_or_default();
      assert_eq!(visible(&link), "[x.com](https://a.example)");
   }

   #[test]
   fn empty_parts_give_nothing() {
      assert_eq!(masked("", "https://a.example", false, 1), None);
      assert_eq!(masked("x", "  ", false, 1), None);
      assert_eq!(masked("x", "<>", false, 1), None);
   }
}
