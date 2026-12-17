//! How late a message came and what its mark looks like.

/// How far off the nonces of Discord's old Kotlin Android client are.
const KOTLIN_MS: i64 = 1_471_228_928;
const DAY_MS: i64 = 86_400_000;
const TROLL_MS: i64 = 120_000;

const BARS: [&str; 3] = [
   "M4.8001 12C4.8001 11.5576 4.51344 11.2 4.16023 11.2H2.23997C1.88676 11.2 1.6001 11.5576 1.6001 12V13.6C1.6001 14.0424 1.88676 14.4 2.23997 14.4H4.15959C4.5128 14.4 4.79946 14.0424 4.79946 13.6L4.8001 12Z",
   "M9.6001 7.12724C9.6001 6.72504 9.31337 6.39998 8.9601 6.39998H7.0401C6.68684 6.39998 6.40011 6.72504 6.40011 7.12724V13.6727C6.40011 14.0749 6.68684 14.4 7.0401 14.4H8.9601C9.31337 14.4 9.6001 14.0749 9.6001 13.6727V7.12724Z",
   "M14.4001 2.31109C14.4001 1.91784 14.1134 1.59998 13.7601 1.59998H11.8401C11.4868 1.59998 11.2001 1.91784 11.2001 2.31109V13.6888C11.2001 14.0821 11.4868 14.4 11.8401 14.4H13.7601C14.1134 14.4 14.4001 14.0821 14.4001 13.6888V2.31109Z",
];

/// Which bars are lit, and in what color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
   /// The old Android client and no delay: two green bars.
   Kotlin,
   /// Two yellow bars.
   Late,
   /// One red bar.
   VeryLate,
   /// No bar lit: two minutes or more, or a clock ahead of Discord's.
   Off,
}

impl Level {
   #[must_use]
   pub const fn color(self) -> u32 {
      match self {
         Self::Kotlin => 0xFF23_A55A,
         Self::Late => 0xFFF0_B232,
         Self::VeryLate => 0xFFF2_3F43,
         Self::Off => 0xFF80_848E,
      }
   }

   const fn lit(self) -> usize {
      match self {
         Self::Kotlin | Self::Late => 2,
         Self::VeryLate => 1,
         Self::Off => 0,
      }
   }

   /// The bars as one shape. An icon takes a single color, so the unlit ones
   /// are the same color, fainter.
   #[must_use]
   pub fn bars(self) -> String {
      let lit = self.lit();
      let paths: String = BARS
         .iter()
         .enumerate()
         .map(|(index, path)| {
            let opacity = if lit == 0 || index < lit { "1" } else { "0.3" };
            format!(r#"<path fill-opacity="{opacity}" d="{path}"/>"#)
         })
         .collect();
      format!(
         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">{paths}</svg>"#
      )
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Latency {
   pub level: Level,
   pub words: String,
}

fn counted(count: i64, unit: &str) -> String {
   let plural = if count == 1 { "" } else { "s" };
   format!("{count} {unit}{plural}")
}

/// `ms` as "1 minute and 5 seconds".
#[must_use]
pub fn duration(ms: i64, millis: bool) -> String {
   let mut parts: Vec<String> = [
      (ms / DAY_MS, "day"),
      (ms / 3_600_000 % 24, "hour"),
      (ms / 60_000 % 60, "minute"),
      (ms / 1000 % 60, "second"),
      (if millis { ms % 1000 } else { 0 }, "millisecond"),
   ]
   .into_iter()
   .filter(|(count, _)| *count > 0)
   .map(|(count, unit)| counted(count, unit))
   .collect();
   let Some(last) = parts.pop() else {
      return "0 seconds".to_owned();
   };
   if parts.is_empty() {
      last
   } else {
      format!("{} and {last}", parts.join(", "))
   }
}

/// What a message stamped `delta` milliseconds after its sender's clock shows,
/// or `None` below `threshold` seconds.
#[must_use]
pub fn latency(delta: i64, threshold: f64, detect_kotlin: bool, millis: bool) -> Option<Latency> {
   #[expect(clippy::cast_possible_truncation, reason = "seconds, clamped to a day")]
   let threshold = (threshold.clamp(0.0, 86_400.0) * 1000.0) as i64;
   let mut delta = if millis {
      delta
   } else {
      (delta + 500).div_euclid(1000) * 1000
   };
   let mut kotlin = false;
   if -delta >= KOTLIN_MS - DAY_MS {
      kotlin = detect_kotlin;
      delta += KOTLIN_MS;
      if !millis {
         delta = (delta + 500).div_euclid(1000) * 1000;
      }
   }
   let ahead = delta < 0;
   let delta = delta.abs();
   let late = delta >= threshold && delta > 0;
   if !late && !kotlin {
      return None;
   }
   let mut words = match (late, ahead) {
      (false, _) => String::new(),
      (true, true) => format!("clock is {} ahead", duration(delta, millis)),
      (true, false) => format!("sent {} late", duration(delta, millis)),
   };
   if kotlin {
      if !words.is_empty() {
         words.push_str(", ");
      }
      words.push_str("old Discord Android client");
   }
   let level = if kotlin {
      Level::Kotlin
   } else if delta >= TROLL_MS || ahead {
      Level::Off
   } else if delta >= threshold * 2 {
      Level::VeryLate
   } else {
      Level::Late
   };
   Some(Latency { level, words })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn colors_by_how_late_it_is() {
      let level = |ms| latency(ms, 2.0, true, false).map(|latency| latency.level);
      assert_eq!(level(1_400), None);
      assert_eq!(level(2_000), Some(Level::Late));
      assert_eq!(level(4_000), Some(Level::VeryLate));
      assert_eq!(level(120_000), Some(Level::Off));
      assert_eq!(level(-3_000), Some(Level::Off));
   }

   #[test]
   fn says_how_long_in_words() {
      assert_eq!(duration(65_000, false), "1 minute and 5 seconds");
      assert_eq!(duration(2_250, true), "2 seconds and 250 milliseconds");
      assert_eq!(duration(0, false), "0 seconds");
      let ahead = latency(-3_000, 2.0, true, false).expect("marked");
      assert_eq!(ahead.words, "clock is 3 seconds ahead");
   }

   #[test]
   fn spots_the_old_android_client() {
      let found = latency(300 - KOTLIN_MS, 2.0, true, false).expect("marked");
      assert_eq!(found.level, Level::Kotlin);
      assert_eq!(found.words, "old Discord Android client");
      assert_eq!(latency(300 - KOTLIN_MS, 2.0, false, false), None);
   }
}
