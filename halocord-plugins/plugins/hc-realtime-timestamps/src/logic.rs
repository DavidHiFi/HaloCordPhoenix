//! When a message was sent, read from its id. Kept free of the SDK so it tests on the host.

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// Unix milliseconds `id` was made at.
pub fn sent_ms(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// The time of day at `ms` shifted by `offset_minutes`, with seconds.
pub fn clock(ms: u64, offset_minutes: i32, twelve: bool) -> String {
   let local = i64::try_from(ms / 1000).unwrap_or(0) + i64::from(offset_minutes) * 60;
   let day = local.rem_euclid(86_400);
   let (hour, minute, second) = (day / 3600, day / 60 % 60, day % 60);
   if !twelve {
      return format!("{hour:02}:{minute:02}:{second:02}");
   }
   let half = if hour < 12 { "AM" } else { "PM" };
   let hour = match hour % 12 {
      0 => 12,
      other => other,
   };
   format!("{hour}:{minute:02}:{second:02} {half}")
}

/// Discord markup that each viewer's client draws as a time with seconds.
pub fn markup(ms: u64, style: char) -> String {
   format!("<t:{}:{style}>", ms / 1000)
}

/// `label` and `time` joined, or `time` alone when the label is empty.
pub fn line(label: &str, time: &str) -> String {
   let label = label.trim();
   if label.is_empty() { time.to_owned() } else { format!("{label} {time}") }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Made-up id from 2024-06-01 15:34:21.250 UTC.
   const ID: u64 = (1_717_256_061_250 - DISCORD_EPOCH) << 22;

   #[test]
   fn reads_time_from_id() {
      assert_eq!(sent_ms(ID), 1_717_256_061_250);
   }

   #[test]
   fn twenty_four_hour() {
      assert_eq!(clock(sent_ms(ID), 0, false), "15:34:21");
      assert_eq!(clock(sent_ms(ID), 600, false), "01:34:21");
      assert_eq!(clock(sent_ms(ID), -960, false), "23:34:21");
   }

   #[test]
   fn twelve_hour() {
      assert_eq!(clock(sent_ms(ID), 0, true), "3:34:21 PM");
      assert_eq!(clock(sent_ms(ID), 510, true), "12:04:21 AM");
   }

   #[test]
   fn markup_and_label() {
      assert_eq!(markup(sent_ms(ID), 'T'), "<t:1717256061:T>");
      assert_eq!(line(" Sent ", "15:34:21"), "Sent 15:34:21");
      assert_eq!(line("", "15:34:21"), "15:34:21");
   }
}
