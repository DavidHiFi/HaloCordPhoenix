//! Love scores, with no Sunbird calls, so it tests on the host.

/// A score from 0 to 100 that is the same for a pair in either order, and the same as the
/// original plugin gave: a 31-step hash over the sorted, trimmed, lower-cased names.
#[must_use]
pub fn score(a: &str, b: &str) -> u32 {
   let mut names = [utf16(a), utf16(b)];
   names.sort();
   let joined: Vec<u16> = names[0]
      .iter()
      .chain("💕".encode_utf16().collect::<Vec<_>>().iter())
      .chain(names[1].iter())
      .copied()
      .collect();
   let hash = joined
      .iter()
      .fold(0_u32, |hash, &unit| hash.wrapping_mul(31).wrapping_add(u32::from(unit)));
   hash % 101
}

/// The heart the original shows for `pct`.
#[must_use]
pub const fn heart(pct: u32) -> &'static str {
   match pct {
      81.. => "💞",
      51..=80 => "💖",
      26..=50 => "💗",
      _ => "💔",
   }
}

/// The whole line: heart, both names in bold and the score.
#[must_use]
pub fn line(a: &str, b: &str) -> String {
   let pct = score(a, b);
   format!("{} **{a}** + **{b}** = **{pct}%**", heart(pct))
}

fn utf16(name: &str) -> Vec<u16> {
   name.trim().to_lowercase().encode_utf16().collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn same_either_way() {
      assert_eq!(score("Alex", "Sam"), score("sam ", " ALEX"));
   }

   #[test]
   fn stays_in_range() {
      for (a, b) in [("a", "b"), ("", ""), ("🎉", "x"), ("long name here", "z")] {
         assert!(score(a, b) <= 100);
      }
   }

   #[test]
   fn matches_the_original_hash() {
      // JavaScript: [..].sort().join("💕"), h = (h * 31 + code) >>> 0, h % 101.
      let mut hash = 0_u32;
      for unit in "a💕b".encode_utf16() {
         hash = hash.wrapping_mul(31).wrapping_add(u32::from(unit));
      }
      assert_eq!(score("b", "a"), hash % 101);
   }

   #[test]
   fn hearts() {
      assert_eq!(heart(100), "💞");
      assert_eq!(heart(81), "💞");
      assert_eq!(heart(80), "💖");
      assert_eq!(heart(50), "💗");
      assert_eq!(heart(25), "💔");
   }
}
