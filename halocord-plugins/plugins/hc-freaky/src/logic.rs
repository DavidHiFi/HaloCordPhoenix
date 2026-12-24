//! Freaky's letter map and ending, as in TestCord's plugin.

const LOWER: &str = "𝓪𝓫𝓬𝓭𝓮𝓯𝓰𝓱𝓲𝓳𝓴𝓵𝓶𝓷𝓸𝓹𝓺𝓻𝓼𝓽𝓾𝓿𝔀𝔁𝔂𝔃";
const UPPER: &str = "𝓐𝓑𝓒𝓓𝓔𝓕𝓖𝓗𝓘𝓙𝓚𝓛𝓜𝓝𝓞𝓟𝓠𝓡𝓢𝓣𝓤𝓥𝓦𝓧𝓨𝓩";

fn script(letter: char) -> char {
   let (set, base) = if letter.is_ascii_lowercase() {
      (LOWER, b'a')
   } else if letter.is_ascii_uppercase() {
      (UPPER, b'A')
   } else {
      return letter;
   };
   let index = usize::from(letter as u8 - base);
   set.chars().nth(index).unwrap_or(letter)
}

/// The freaky text: script letters, "freaky" for blank input, then a tongue or a heart.
/// `roll` is a number from 0 to 99 and `tongue_chance` the percent that gets the tongue.
#[must_use]
pub fn freaky(text: &str, roll: u64, tongue_chance: f64, tongue: &str, heart: &str) -> String {
   let trimmed = text.trim();
   let source = if trimmed.is_empty() { "freaky" } else { trimmed };
   let mut out: String = source.chars().map(script).collect();
   #[expect(clippy::cast_precision_loss, reason = "a number under 100")]
   let ending = if (roll as f64) < tongue_chance { tongue } else { heart };
   if !ending.is_empty() {
      out.push(' ');
      out.push_str(ending);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn maps_letters() {
      assert_eq!(freaky("Hi 2", 99, 25.0, "👅", "❤️"), "𝓗𝓲 2 ❤️");
      assert_eq!(freaky("xyz", 0, 25.0, "👅", "❤️"), "𝔁𝔂𝔃 👅");
   }

   #[test]
   fn blank_is_freaky() {
      assert_eq!(freaky("  ", 50, 25.0, "👅", "❤️"), "𝓯𝓻𝓮𝓪𝓴𝔂 ❤️");
   }

   #[test]
   fn empty_ending_adds_nothing() {
      assert_eq!(freaky("a", 0, 25.0, "", "x"), "𝓪");
   }
}
