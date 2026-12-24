/// One sound trigger: patterns that play a sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
   pub patterns:       Vec<String>,
   pub sound:          String,
   pub volume:         f64,
   pub case_sensitive: bool,
}

impl Trigger {
   /// What the window for a new trigger starts with.
   #[must_use]
   pub const fn empty() -> Self {
      Self { patterns: Vec::new(), sound: String::new(), volume: 0.5, case_sensitive: false }
   }

   /// Whether both play the same sound for the same patterns, in any order.
   #[must_use]
   pub fn same(&self, other: &Self) -> bool {
      let sorted = |one: &Self| {
         let mut patterns = one.patterns.clone();
         patterns.sort();
         patterns
      };
      self.sound == other.sound && sorted(self) == sorted(other)
   }

   /// The trigger as it is saved, or what is wrong with it.
   pub fn checked(&self) -> Result<Self, &'static str> {
      if self.patterns.iter().any(|pattern| pattern.trim().is_empty()) {
         return Err("Error: Patterns must have at least one non-space character.");
      }
      let mut patterns = self.patterns.iter().enumerate();
      if patterns.any(|(at, pattern)| self.patterns[..at].contains(pattern)) {
         return Err("Error: Duplicate patterns defined.");
      }
      let sound = self.sound.trim();
      if sound.is_empty() {
         return Err("Error: Sound URLs cannot be empty.");
      }
      Ok(Self { sound: sound.to_owned(), ..self.clone() })
   }

   /// Whether the window lets it be saved at all.
   #[must_use]
   pub fn ready(&self) -> bool {
      !self.patterns.is_empty() && !self.sound.trim().is_empty()
   }
}

/// The triggers without later copies of an earlier one.
#[must_use]
pub fn unique(triggers: Vec<Trigger>) -> Vec<Trigger> {
   let mut kept: Vec<Trigger> = Vec::new();
   for trigger in triggers {
      if !kept.iter().any(|one| one.same(&trigger)) {
         kept.push(trigger);
      }
   }
   kept
}

/// `text` as a regular expression that matches only itself.
#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      if r"\^$.*+?()[]{}|/".contains(letter) {
         out.push('\\');
      }
      out.push(letter);
   }
   out
}

/// Playback volume as a percentage, 0 to 100.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=100")]
pub fn percent(volume: f64) -> u8 {
   if volume.is_finite() { (volume.clamp(0.0, 1.0) * 100.0).round() as u8 } else { 0 }
}

/// `text`, cut in the middle when it is longer than `most` letters.
#[must_use]
pub fn clip(text: &str, most: usize) -> String {
   let letters: Vec<char> = text.chars().collect();
   if letters.len() <= most {
      return text.to_owned();
   }
   let tail = most / 2;
   let head = most.saturating_sub(tail + 1);
   letters[..head].iter().chain(&['…']).chain(&letters[letters.len() - tail..]).collect()
}

#[cfg(test)]
mod tests {
   use super::{
      Trigger,
      clip,
      escape,
      percent,
      unique,
   };

   fn trigger(patterns: &[&str], sound: &str) -> Trigger {
      Trigger {
         patterns: patterns.iter().map(|one| (*one).to_owned()).collect(),
         sound: sound.to_owned(),
         ..Trigger::empty()
      }
   }

   #[test]
   fn a_trigger_is_checked_like_the_original() {
      assert_eq!(trigger(&["a"], " b.wav ").checked().unwrap().sound, "b.wav");
      assert!(trigger(&["a", " "], "b.wav").checked().unwrap_err().contains("non-space"));
      assert!(trigger(&["a", "a"], "b.wav").checked().unwrap_err().contains("Duplicate"));
      assert!(trigger(&["a"], " ").checked().unwrap_err().contains("Sound URLs"));
   }

   #[test]
   fn saving_needs_a_pattern_and_a_sound() {
      assert!(trigger(&["a"], "b.wav").ready());
      assert!(!trigger(&[], "b.wav").ready());
      assert!(!trigger(&["a"], "  ").ready());
   }

   #[test]
   fn the_order_of_patterns_makes_no_difference() {
      let (one, two) = (trigger(&["a", "b"], "x"), trigger(&["b", "a"], "x"));
      assert!(one.same(&two));
      assert!(!one.same(&trigger(&["a", "b"], "y")));
      let last = trigger(&["c"], "x");
      assert_eq!(unique(vec![one.clone(), two, last.clone()]), vec![one, last]);
   }

   #[test]
   fn escaped_text_matches_itself() {
      assert_eq!(escape(":("), r":\(");
      assert_eq!(escape("c++"), r"c\+\+");
   }

   #[test]
   fn volume_is_a_whole_percentage() {
      assert_eq!(percent(0.5), 50);
      assert_eq!(percent(0.29), 29);
      assert_eq!(percent(2.0), 100);
      assert_eq!(percent(f64::NAN), 0);
   }

   #[test]
   fn long_text_loses_its_middle() {
      assert_eq!(clip("short", 9), "short");
      assert_eq!(clip("abcdefghijkl", 7), "abc…jkl");
   }
}
