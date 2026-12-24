//! FloodPanel's sending maths, as in TestCord's plugin: delays, chances, nonces and
//! the lines of a loaded text file. Random picks come from a caller seed (xorshift).

/// The built-in phrases, exactly as the original ships them.
pub const DEFAULT_PHRASES: &[&str] = &["t'as pute d'yemma", "ta chienne d'yemma sale suceuse de bite", "mechante tchoupeuse que t'es w'Allah", "t'es un geek un ptn de nerd", "hm ?", "SUCEUSE DE BEUTEU", "TU KIFF ?", "AU FOND DTA GE-GOR", "DE PTITE SUCEUSE", "SALE CHINNE", "GRANDE LANGUEUSE", "TA SAINTE PUTE DE MERE", "ENFANT DE CATIN", "ENFANT DE VIOLE", "TA PTITE SOEUR LA CATIN D'CHIENNE", "sale ptite chienne t'as pute d'yemma qui se soumet a moi", "je vais te hmak ta chienne d'yemma sale suceuse de bite", "mechante tchoupeuse que t'es w'Allah tu sais rien faire", "t'es un geek un ptn de nerd sale chienne t'es immonde"];

/// The delay choices the original offers between messages.
pub const DELAY_OPTIONS_MS: &[u64] = &[0, 50, 100, 250, 500, 1000, 2000, 5000];

/// The next xorshift64 value, also kept as the caller's state.
pub fn next_random(state: &mut u64) -> u64 {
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

/// How a delay choice reads: `500ms`, or `2s` for whole seconds.
#[must_use]
pub fn delay_label(ms: u64) -> String {
   if ms >= 1000 && ms % 1000 == 0 {
      format!("{}s", ms / 1000)
   } else {
      format!("{ms}ms")
   }
}

/// The offered delay nearest to `wanted`, for opening the panel on a setting.
#[must_use]
pub fn nearest_delay(wanted: f64) -> u64 {
   let wanted = wanted.max(0.0);
   DELAY_OPTIONS_MS
      .iter()
      .min_by_key(|&&option| (option as f64 - wanted).abs() as u64)
      .copied()
      .unwrap_or(500)
}

/// Phrases from a loaded text file: one per line, trimmed, blanks dropped.
#[must_use]
pub fn lines_from_text(text: &str) -> Vec<String> {
   text.lines()
      .map(|line| line.trim().to_owned())
      .filter(|line| !line.is_empty())
      .collect()
}

/// The wait before the next send: the picked delay (50 ms when 0 was picked, as in the
/// original), plus any extra hold such as the 1 s after a rate limit.
#[must_use]
pub fn effective_delay(picked_ms: u64, extra_ms: u64) -> u64 {
   (if picked_ms > 0 { picked_ms } else { 50 }) + extra_ms
}

/// Discord's snowflake-shaped nonce from the original: the time since Discord's epoch,
/// shifted left 22 bits, with 22 random bits under it.
#[must_use]
pub fn make_nonce(now_ms: u64, rand: u64) -> String {
   let shifted = (now_ms.saturating_sub(1_420_070_400_000) as u128) << 22;
   (shifted | (rand & 0x3F_FFFF) as u128).to_string()
}

/// Which phrase goes next: a random one, or the list in order from `sequential`.
#[must_use]
pub fn pick_index(len: usize, shuffle: bool, sequential: u64, state: &mut u64) -> usize {
   if len == 0 {
      return 0;
   }
   if shuffle {
      (next_random(state) % len as u64) as usize
   } else {
      (sequential % len as u64) as usize
   }
}

fn escaped(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out
}

/// The JSON body for one flooded message, with its nonce.
#[must_use]
pub fn body(content: &str, nonce: &str) -> String {
   format!(
      "{{\"content\":\"{}\",\"nonce\":\"{}\",\"tts\":false}}",
      escaped(content),
      escaped(nonce)
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn labels_and_nearest() {
      assert_eq!(delay_label(0), "0ms");
      assert_eq!(delay_label(250), "250ms");
      assert_eq!(delay_label(2000), "2s");
      assert_eq!(nearest_delay(500.0), 500);
      assert_eq!(nearest_delay(700.0), 500);
      assert_eq!(nearest_delay(900.0), 1000);
      assert_eq!(nearest_delay(-5.0), 0);
   }

   #[test]
   fn delays_and_lines() {
      assert_eq!(effective_delay(0, 0), 50);
      assert_eq!(effective_delay(250, 1000), 1250);
      assert_eq!(lines_from_text(" a \n\nb\r\n  \nc"), ["a".to_owned(), "b".to_owned(), "c".to_owned()]);
      assert!(lines_from_text("").is_empty());
   }

   #[test]
   fn nonces_carry_time() {
      let nonce = make_nonce(1_420_070_400_000 + 1000, 5);
      assert_eq!(nonce, ((1000u128) << 22 | 5).to_string());
      assert_eq!(make_nonce(1_420_070_400_000 + 1000, u64::MAX), ((1000u128) << 22 | 0x3F_FFFF).to_string());
   }

   #[test]
   fn picking() {
      let mut state = 9;
      assert_eq!(pick_index(0, true, 0, &mut state), 0);
      assert_eq!(pick_index(19, false, 25, &mut state), 6);
      let first = pick_index(19, true, 0, &mut state);
      assert!(first < 19);
      assert_eq!(DEFAULT_PHRASES.len(), 19);
   }

   #[test]
   fn body_shape() {
      assert_eq!(body("a \"b\"", "7"), "{\"content\":\"a \\\"b\\\"\",\"nonce\":\"7\",\"tts\":false}");
   }
}
