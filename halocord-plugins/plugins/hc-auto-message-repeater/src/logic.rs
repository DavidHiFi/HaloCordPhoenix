//! AutoMessageRepeater's timing and filler sentences, as in TestCord's plugin. Random
//! picks come from a caller seed (xorshift) so tests stay exact.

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

fn below(state: &mut u64, bound: usize) -> usize {
   if bound == 0 {
      0
   } else {
      (next_random(state) % bound as u64) as usize
   }
}

/// A delay word like `250ms`, `5s`, `2m` or `1h` in milliseconds. Anything else reads as 1s.
#[must_use]
pub fn parse_delay(text: &str) -> u64 {
   let text = text.trim();
   let split = text.find(|letter: char| !letter.is_ascii_digit());
   let Some(split) = split.filter(|at| *at > 0) else {
      return 1000;
   };
   let Ok(value) = text[..split].parse::<u64>() else {
      return 1000;
   };
   match &text[split..] {
      "ms" => value,
      "s" => value * 1000,
      "m" => value * 60_000,
      "h" => value * 3_600_000,
      _ => 1000,
   }
}

/// The wait before an entry next fires: its delay, with the original's ±25 ms wobble when
/// switched on. Never under 100 ms, so a `1ms` entry cannot spin the loop flat out.
#[must_use]
pub fn next_delay(parsed_ms: u64, variable: bool, state: &mut u64) -> u64 {
   let mut delay = parsed_ms as i64;
   if variable {
      delay += below(state, 51) as i64 - 25;
   }
   delay.max(100) as u64
}

/// A filler sentence of 4 to 8 words from the list, capitalised, like the original. An
/// empty list gives "Hello world.".
#[must_use]
pub fn random_sentence(word_list: &str, state: &mut u64) -> String {
   let words: Vec<&str> = word_list.split_whitespace().collect();
   if words.is_empty() {
      return "Hello world.".to_owned();
   }
   let count = 4 + below(state, 5);
   let mut sentence: Vec<String> = (0..count).map(|_| words[below(state, words.len())].to_owned()).collect();
   if let Some(first) = sentence.first_mut() {
      let mut letters = first.chars();
      if let Some(head) = letters.next() {
         *first = head.to_ascii_uppercase().to_string() + letters.as_str();
      }
   }
   format!("{}.", sentence.join(" "))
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

/// The JSON body that posts `content`.
#[must_use]
pub fn body(content: &str) -> String {
   format!("{{\"content\":\"{}\",\"tts\":false,\"flags\":0}}", escaped(content))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn delays_parse() {
      assert_eq!(parse_delay("250ms"), 250);
      assert_eq!(parse_delay("5s"), 5000);
      assert_eq!(parse_delay("2m"), 120_000);
      assert_eq!(parse_delay("1h"), 3_600_000);
      assert_eq!(parse_delay("soon"), 1000);
      assert_eq!(parse_delay("12x"), 1000);
      assert_eq!(parse_delay(""), 1000);
      assert_eq!(parse_delay(" 3s "), 3000);
   }

   #[test]
   fn wobble_stays_near() {
      let mut state = 7;
      for _ in 0..50 {
         let delay = next_delay(1000, true, &mut state);
         assert!((975..=1025).contains(&delay), "{delay}");
      }
      assert_eq!(next_delay(1, true, &mut state), 100);
      assert_eq!(next_delay(5000, false, &mut state), 5000);
   }

   #[test]
   fn filler_sentences() {
      assert_eq!(random_sentence("", &mut 1), "Hello world.");
      let mut state = 3;
      let sentence = random_sentence("the cat sat on mats here today", &mut state);
      let words = sentence.trim_end_matches('.').split(' ').count();
      assert!((4..=8).contains(&words), "{sentence}");
      assert!(sentence.ends_with('.'));
      assert!(sentence.chars().next().is_some_and(char::is_uppercase));
      assert_eq!(
         random_sentence("the cat sat on mats here today", &mut 3),
         sentence
      );
   }

   #[test]
   fn body_escapes() {
      assert_eq!(body("hi \"you\"\n"), "{\"content\":\"hi \\\"you\\\"\\n\",\"tts\":false,\"flags\":0}");
   }
}
