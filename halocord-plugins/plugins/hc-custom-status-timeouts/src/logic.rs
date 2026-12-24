//! Timeout presets for the online status, as CustomStatusTimeouts builds them.

/// One duration on the list. `secs` is `None` for Forever.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
   pub secs:  Option<u64>,
   pub label: String,
}

const SECOND: u64 = 1;
const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;
/// The original counts a month as 30 days.
const MONTH: u64 = 30 * DAY;

/// Durations Discord's own status menu already offers, with the name its `set_status_for`
/// command takes for each.
const NATIVE: [(u64, &str); 5] = [
   (15 * MINUTE, "fifteen_minutes"),
   (HOUR, "one_hour"),
   (8 * HOUR, "eight_hours"),
   (DAY, "one_day"),
   (3 * DAY, "three_days"),
];

/// Reads a list like "5, 10, 30": whole numbers above zero, anything else skipped.
#[must_use]
pub fn numbers(text: &str) -> Vec<u64> {
   text
      .split(',')
      .filter_map(|part| part.trim().parse::<u64>().ok())
      .filter(|&n| n > 0)
      .collect()
}

fn label(count: u64, unit: &str) -> String {
   let s = if count == 1 { "" } else { "s" };
   format!("For {count} {unit}{s}")
}

/// Names a length of time the way the original does, in the largest unit that divides it.
#[must_use]
pub fn name(secs: u64) -> String {
   const UNITS: [(u64, &str); 6] = [
      (MONTH, "Month"),
      (WEEK, "Week"),
      (DAY, "Day"),
      (HOUR, "Hour"),
      (MINUTE, "Minute"),
      (SECOND, "Second"),
   ];
   for (size, unit) in UNITS {
      if secs >= size && secs.is_multiple_of(size) {
         return label(secs / size, unit);
      }
   }
   label(secs, "Second")
}

/// The extra durations from the settings, as typed.
pub struct Extras<'a> {
   pub seconds: &'a str,
   pub minutes: &'a str,
   pub hours:   &'a str,
   pub days:    &'a str,
}

/// Discord's own durations, the fixed weeks and months, and the extras, shortest first, with
/// Forever at the top or the bottom.
#[must_use]
pub fn presets(extras: &Extras, forever_on_top: bool) -> Vec<Preset> {
   let mut secs: Vec<u64> = NATIVE.iter().map(|&(secs, _)| secs).collect();
   secs.extend([WEEK, 2 * WEEK, 3 * WEEK, 2 * MONTH, 4 * MONTH]);
   for (text, unit) in [
      (extras.seconds, SECOND),
      (extras.minutes, MINUTE),
      (extras.hours, HOUR),
      (extras.days, DAY),
   ] {
      secs.extend(numbers(text).into_iter().map(|n| n.saturating_mul(unit)));
   }
   secs.sort_unstable();
   secs.dedup();
   let mut list: Vec<Preset> = secs
      .into_iter()
      .map(|secs| Preset {
         secs:  Some(secs),
         label: name(secs),
      })
      .collect();
   let forever = Preset {
      secs:  None,
      label: "Forever".to_owned(),
   };
   if forever_on_top {
      list.insert(0, forever);
   } else {
      list.push(forever);
   }
   list
}

/// The `set_status_for` duration name for a length Discord knows itself.
#[must_use]
pub fn native(secs: Option<u64>) -> Option<&'static str> {
   match secs {
      None => Some("forever"),
      Some(secs) => NATIVE.iter().find(|&&(size, _)| size == secs).map(|&(_, name)| name),
   }
}

/// The JSON `set_status_for` takes.
#[must_use]
pub fn status_args(status: &str, duration: &str) -> String {
   format!("{{\"status\":\"{status}\",\"duration\":\"{duration}\"}}")
}

/// How long to sleep next, in milliseconds, before the status set until `until_ms` runs out;
/// `None` once it has.
#[must_use]
pub fn wait_ms(until_ms: u64, now_ms: u64) -> Option<u32> {
   let left = until_ms.checked_sub(now_ms).filter(|&left| left > 0)?;
   Some(u32::try_from(left).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn defaults() -> Extras<'static> {
      Extras {
         seconds: "15, 30, 45",
         minutes: "5, 10, 30",
         hours:   "2, 4, 6, 12",
         days:    "1, 2",
      }
   }

   #[test]
   fn reads_lists() {
      assert_eq!(numbers("5, 10 ,30"), [5, 10, 30]);
      assert_eq!(numbers("a, 0, -3, 7"), [7]);
      assert!(numbers("").is_empty());
   }

   #[test]
   fn names_like_the_original() {
      assert_eq!(name(15), "For 15 Seconds");
      assert_eq!(name(60), "For 1 Minute");
      assert_eq!(name(90), "For 90 Seconds");
      assert_eq!(name(DAY), "For 1 Day");
      assert_eq!(name(2 * WEEK), "For 2 Weeks");
      assert_eq!(name(4 * MONTH), "For 4 Months");
   }

   #[test]
   fn default_list_is_sorted_and_unique() {
      let list = presets(&defaults(), true);
      assert_eq!(list[0].label, "Forever");
      assert_eq!(list[1].label, "For 15 Seconds");
      assert_eq!(list.last().map(|p| p.label.as_str()), Some("For 4 Months"));
      let days = list.iter().filter(|p| p.secs == Some(DAY)).count();
      assert_eq!(days, 1);
      let secs: Vec<u64> = list.iter().filter_map(|p| p.secs).collect();
      assert!(secs.windows(2).all(|pair| pair[0] < pair[1]));
   }

   #[test]
   fn forever_at_the_bottom() {
      let list = presets(&defaults(), false);
      assert_eq!(list.last().map(|p| p.secs), Some(None));
   }

   #[test]
   fn native_names() {
      assert_eq!(native(None), Some("forever"));
      assert_eq!(native(Some(HOUR)), Some("one_hour"));
      assert_eq!(native(Some(3 * DAY)), Some("three_days"));
      assert_eq!(native(Some(2 * HOUR)), None);
   }

   #[test]
   fn args_text() {
      assert_eq!(status_args("dnd", "forever"), r#"{"status":"dnd","duration":"forever"}"#);
   }

   #[test]
   fn waits() {
      assert_eq!(wait_ms(5_000, 2_000), Some(3_000));
      assert_eq!(wait_ms(2_000, 2_000), None);
      assert_eq!(wait_ms(1_000, 2_000), None);
      assert_eq!(wait_ms(u64::MAX, 0), Some(u32::MAX));
   }
}
