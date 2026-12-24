/// One sound trigger: words that play a sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
   pub patterns:       Vec<String>,
   pub sound:          String,
   pub volume:         f64,
   pub case_sensitive: bool,
}

/// A trigger that matched, with where its first pattern sits in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
   pub at:     usize,
   pub sound:  String,
   pub volume: f64,
}

/// Byte position of `needle` in `haystack`, case-folded when asked. Patterns
/// are plain words and emoji here, not regular expressions.
#[must_use]
pub fn find(haystack: &str, needle: &str, case_sensitive: bool) -> Option<usize> {
   if needle.is_empty() {
      return None;
   }
   if case_sensitive {
      haystack.find(needle)
   } else {
      haystack.to_lowercase().find(&needle.to_lowercase())
   }
}

/// The triggers a message sets off, in the order their words appear.
#[must_use]
pub fn hits(triggers: &[Trigger], content: &str) -> Vec<Hit> {
   let mut out: Vec<Hit> = Vec::new();
   for trigger in triggers {
      if trigger.sound.trim().is_empty() {
         continue;
      }
      let first = trigger
         .patterns
         .iter()
         .filter_map(|pattern| find(content, pattern.trim(), trigger.case_sensitive))
         .min();
      if let Some(at) = first {
         out.push(Hit { at, sound: trigger.sound.trim().to_owned(), volume: trigger.volume });
      }
   }
   out.sort_by_key(|hit| hit.at);
   out
}

/// Playback volume as a percentage, 0 to 100.
#[must_use]
pub fn percent(volume: f64) -> u8 {
   if volume.is_finite() {
      let value = volume.clamp(0.0, 1.0) * 100.0;
      value as u8
   } else {
      0
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Trigger,
      find,
      hits,
      percent,
   };

   fn trigger(patterns: &[&str], sound: &str) -> Trigger {
      Trigger { patterns: patterns.iter().map(|one| one.to_string()).collect(), sound: sound.to_owned(), volume: 0.5, case_sensitive: false }
   }

   #[test]
   fn plain_words_match() {
      assert_eq!(find("well hello there", "hello", true), Some(5));
      assert_eq!(find("well hello", "HELLO", false), Some(5));
      assert_eq!(find("well hello", "HELLO", true), None);
      assert_eq!(find("abc", "", false), None);
   }

   #[test]
   fn hits_follow_text_order() {
      let triggers = vec![trigger(&["later"], "b.wav"), trigger(&["early"], "a.wav")];
      let got = hits(&triggers, "early then later");
      assert_eq!(got.len(), 2);
      assert_eq!(got[0].sound, "a.wav");
      assert_eq!(got[1].sound, "b.wav");
   }

   #[test]
   fn empty_sound_never_plays() {
      assert!(hits(&[trigger(&["hey"], "  ")], "hey you").is_empty());
   }

   #[test]
   fn volume_clamps() {
      assert_eq!(percent(0.5), 50);
      assert_eq!(percent(2.0), 100);
      assert_eq!(percent(-1.0), 0);
      assert_eq!(percent(f64::NAN), 0);
   }
}
