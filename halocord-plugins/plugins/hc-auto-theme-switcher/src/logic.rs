//! Works out whether it is the light or the dark part of the day, with no Sunbird calls, so it
//! tests on the host.

const DAY_MINUTES: u32 = 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
   Light,
   Dark,
}

/// `HH:MM` (or `H:MM`, or `HH`) as minutes after midnight.
#[must_use]
pub fn clock(text: &str) -> Option<u32> {
   let text = text.trim();
   let (hours, minutes) = text.split_once(':').unwrap_or((text, "0"));
   let hours: u32 = hours.trim().parse().ok()?;
   let minutes: u32 = minutes.trim().parse().ok()?;
   (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// Minutes after local midnight at `now_ms`, with the device `offset` in seconds east of UTC.
#[must_use]
pub fn local_minutes(now_ms: u64, offset: i32) -> u32 {
   let seconds = i64::try_from(now_ms / 1000).unwrap_or(0) + i64::from(offset);
   u32::try_from(seconds.rem_euclid(86_400) / 60).unwrap_or(0)
}

/// Light from `light` until `dark`, across midnight when `dark` comes first. The same time for
/// both means light all day.
#[must_use]
pub fn mode(now: u32, light: u32, dark: u32) -> Mode {
   let now = now % DAY_MINUTES;
   let is_light = match light.cmp(&dark) {
      std::cmp::Ordering::Equal => true,
      std::cmp::Ordering::Less => (light..dark).contains(&now),
      std::cmp::Ordering::Greater => now >= light || now < dark,
   };
   if is_light { Mode::Light } else { Mode::Dark }
}

/// The loader state that names Windows' app mode.
pub const SYSTEM_STATE: &str = "system-theme";

/// Windows' app mode as a part of the day; anything else falls back to the clock.
#[must_use]
pub fn system_mode(name: &str) -> Option<Mode> {
   match name {
      "light" => Some(Mode::Light),
      "dark" => Some(Mode::Dark),
      _ => None,
   }
}

/// The `http` and `https` links in `text`, one per line or split by spaces.
#[must_use]
pub fn links(text: &str) -> Vec<String> {
   text
      .split_whitespace()
      .filter(|part| part.starts_with("https://") || part.starts_with("http://"))
      .map(str::to_owned)
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_windows_mode() {
      assert_eq!(system_mode("light"), Some(Mode::Light));
      assert_eq!(system_mode("dark"), Some(Mode::Dark));
      assert_eq!(system_mode(""), None);
   }

   #[test]
   fn reads_clock_times() {
      assert_eq!(clock("07:30"), Some(450));
      assert_eq!(clock(" 19 "), Some(1140));
      assert_eq!(clock("24:00"), None);
      assert_eq!(clock("7:60"), None);
      assert_eq!(clock("dusk"), None);
   }

   #[test]
   fn picks_the_part_of_day() {
      assert_eq!(mode(8 * 60, 7 * 60, 19 * 60), Mode::Light);
      assert_eq!(mode(20 * 60, 7 * 60, 19 * 60), Mode::Dark);
      assert_eq!(mode(6 * 60, 7 * 60, 19 * 60), Mode::Dark);
      // A night-shift day: light from 22:00 to 06:00.
      assert_eq!(mode(23 * 60, 22 * 60, 6 * 60), Mode::Light);
      assert_eq!(mode(12 * 60, 22 * 60, 6 * 60), Mode::Dark);
      assert_eq!(mode(3, 5, 5), Mode::Light);
   }

   #[test]
   fn local_time_counts_the_offset() {
      // 1970-01-01 23:00 UTC is 09:00 the next day at UTC+10.
      assert_eq!(local_minutes(23 * 3_600_000, 36_000), 9 * 60);
      assert_eq!(local_minutes(3_600_000, -7_200), 23 * 60);
   }

   #[test]
   fn finds_links() {
      assert_eq!(links("https://a.css\nnope http://b.css"), vec!["https://a.css", "http://b.css"]);
   }
}
