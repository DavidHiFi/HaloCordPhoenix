//! What the clock panel says, and how long until it has to say something else.

/// The seconds put into a short clock: "3:45 PM" and 10 is "3:45:10 PM", "15:45" is "15:45:10".
#[must_use]
pub fn with_seconds(short: &str, second: u32) -> String {
   match short.split_once(' ') {
      Some((digits, half)) => format!("{digits}:{second:02} {half}"),
      None => format!("{short}:{second:02}"),
   }
}

/// "Fri, Dec 18" from the full names.
#[must_use]
pub fn date_line(weekday: &str, month: &str, day: u32) -> String {
   let short = |name: &str| name.chars().take(3).collect::<String>();
   format!("{}, {} {day}", short(weekday), short(month))
}

/// Milliseconds until the shown text changes: the next second, or the next minute.
#[must_use]
pub fn wait_ms(now_ms: u64, seconds: bool) -> u32 {
   let step = if seconds { 1_000 } else { 60_000 };
   (step - now_ms % step) as u32
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn both_clock_faces_take_seconds() {
      assert_eq!(with_seconds("3:45 PM", 7), "3:45:07 PM");
      assert_eq!(with_seconds("15:45", 10), "15:45:10");
   }

   #[test]
   fn the_date_is_short() {
      assert_eq!(date_line("Friday", "December", 11), "Fri, Dec 11");
      assert_eq!(date_line("Saturday", "May", 2), "Sat, May 2");
   }

   #[test]
   fn waits_for_the_next_change() {
      assert_eq!(wait_ms(1_250, true), 750);
      assert_eq!(wait_ms(2_000, true), 1_000);
      assert_eq!(wait_ms(61_000, false), 59_000);
   }
}
