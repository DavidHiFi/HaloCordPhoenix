//! Vibe picking, with no Sunbird calls, so it tests on the host.

/// The original plugin's ten moods.
pub const VIBES: [&str; 10] = [
   "✦ the vibes are immaculate ✦",
   "🌴 endless summer, endless mall 🌴",
   "📼 rewinding to a time that never was 📼",
   "🛍️ welcome to the mall, population: you 🛍️",
   "🌅 chasing a sunset that never sets 🌅",
   "💾 saving your aesthetic... done 💾",
   "🪩 disco ball energy detected 🪩",
   "🌊 floating on a sea of neon 🌊",
   "☎️ this call is being routed through 1987 ☎️",
   "🍹 sipping something pink by the fountain 🍹",
];

/// One mood from the built-in ten (unless `builtin` is off) and the lines of `own`, chosen by
/// `seed`. `None` when both are empty.
#[must_use]
pub fn pick(builtin: bool, own: &str, seed: u64) -> Option<String> {
   let mut all: Vec<&str> = if builtin { VIBES.to_vec() } else { Vec::new() };
   all.extend(own.lines().map(str::trim).filter(|line| !line.is_empty()));
   if all.is_empty() {
      return None;
   }
   let at = usize::try_from(mix(seed) % all.len() as u64).unwrap_or(0);
   all.get(at).map(|&vibe| vibe.to_owned())
}

/// Spreads close seeds, like two commands a millisecond apart, over the whole range.
fn mix(seed: u64) -> u64 {
   let mut value = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
   value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
   value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
   value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn picks_a_builtin() {
      let vibe = pick(true, "", 7).unwrap();
      assert!(VIBES.contains(&vibe.as_str()));
   }

   #[test]
   fn own_lines_only() {
      assert_eq!(pick(false, "\n  just me  \n", 3).as_deref(), Some("just me"));
   }

   #[test]
   fn nothing_to_pick() {
      assert_eq!(pick(false, "  \n", 1), None);
   }

   #[test]
   fn spreads_over_the_list() {
      let seen: std::collections::HashSet<String> =
         (0..200).filter_map(|seed| pick(true, "", seed)).collect();
      assert!(seen.len() > 5);
   }
}
