//! A private day-by-day record of time with Discord open and messages sent.

/// Days kept, today included.
pub const KEEP_DAYS: usize = 14;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Day {
   /// Days since the Unix epoch, in local time.
   pub day:      i64,
   pub minutes:  u64,
   pub messages: u64,
   pub sessions: u64,
}

/// The local day number for `ms` since the epoch, `offset` seconds east of UTC.
pub fn day_of(ms: u64, offset: i32) -> i64 {
   let seconds = i64::try_from(ms / 1000).unwrap_or(i64::MAX - 86_400) + i64::from(offset);
   seconds.div_euclid(86_400)
}

/// Today's entry, added (and old ones dropped) when missing.
pub fn today(days: &mut Vec<Day>, day: i64) -> &mut Day {
   if days.last().is_none_or(|last| last.day != day) {
      days.push(Day { day, ..Day::default() });
      days.sort_by_key(|entry| entry.day);
      days.dedup_by_key(|entry| entry.day);
      let extra = days.len().saturating_sub(KEEP_DAYS);
      days.drain(..extra);
   }
   let index = days.iter().position(|entry| entry.day == day).unwrap_or(days.len() - 1);
   &mut days[index]
}

/// The last `count` days ending on `day`, with empty ones filled in.
pub fn recent(days: &[Day], day: i64, count: i64) -> Vec<Day> {
   (day - count + 1..=day)
      .map(|wanted| {
         days.iter()
            .find(|entry| entry.day == wanted)
            .cloned()
            .unwrap_or(Day { day: wanted, ..Day::default() })
      })
      .collect()
}

pub fn duration(minutes: u64) -> String {
   match (minutes / 60, minutes % 60) {
      (0, rest) => format!("{rest}m"),
      (hours, 0) => format!("{hours}h"),
      (hours, rest) => format!("{hours}h {rest}m"),
   }
}

const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

pub fn weekday(day: i64) -> &'static str {
   WEEKDAYS[usize::try_from(day.rem_euclid(7)).unwrap_or(0)]
}

/// A bar of up to `width` blocks for `value` out of `most`.
pub fn bar(value: u64, most: u64, width: u64) -> String {
   if most == 0 {
      return String::new();
   }
   let filled = (value * width).div_ceil(most).min(width);
   "█".repeat(usize::try_from(filled).unwrap_or(0))
}

pub fn report(days: &[Day], goal: u64) -> String {
   let week: u64 = days.iter().map(|entry| entry.minutes).sum();
   let messages: u64 = days.iter().map(|entry| entry.messages).sum();
   let most = days.iter().map(|entry| entry.minutes).max().unwrap_or(0);
   let mut out = format!(
      "**This week:** {} with Discord open, {messages} messages sent\n",
      duration(week)
   );
   for entry in days {
      out.push_str(&format!(
         "`{} {:>7}` {} {} msgs\n",
         weekday(entry.day),
         duration(entry.minutes),
         bar(entry.minutes, most, 12),
         entry.messages
      ));
   }
   if let Some(last) = days.last()
      && goal > 0
   {
      let note = if last.minutes >= goal {
         "you reached today's goal, a good time to rest".to_owned()
      } else {
         format!("{} left of today's goal", duration(goal - last.minutes))
      };
      out.push_str(&format!("Today: {note}"));
   }
   out.trim_end().to_owned()
}

pub fn encode(days: &[Day]) -> String {
   let rows: Vec<String> = days
      .iter()
      .map(|entry| {
         let Day { day, minutes, messages, sessions } = entry;
         format!("[{day},{minutes},{messages},{sessions}]")
      })
      .collect();
   format!("[{}]", rows.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn local_days() {
      // 1970-01-01 23:30 UTC is the next day ten hours east.
      assert_eq!(day_of(84_600_000, 0), 0);
      assert_eq!(day_of(84_600_000, 36_000), 1);
      assert_eq!(day_of(0, -3600), -1);
      assert_eq!(weekday(0), "Thu");
      assert_eq!(weekday(-1), "Wed");
   }

   #[test]
   fn keeps_two_weeks() {
      let mut days = Vec::new();
      for day in 0..20 {
         today(&mut days, day).minutes += 1;
      }
      today(&mut days, 19).messages += 2;
      assert_eq!(days.len(), KEEP_DAYS);
      assert_eq!(days[0].day, 6);
      assert_eq!(days.last(), Some(&Day { day: 19, minutes: 1, messages: 2, sessions: 0 }));
      let minutes: Vec<u64> = recent(&days, 21, 3).iter().map(|d| d.minutes).collect();
      assert_eq!(minutes, [1, 0, 0]);
      assert_eq!(encode(&days[..1]), "[[6,1,0,0]]");
   }

   #[test]
   fn report_text() {
      assert_eq!(duration(5), "5m");
      assert_eq!(duration(120), "2h");
      assert_eq!(duration(95), "1h 35m");
      assert_eq!(bar(1, 4, 12), "███");
      let days = [Day { day: 0, minutes: 30, messages: 3, sessions: 1 }];
      assert_eq!(
         report(&days, 60),
         "**This week:** 30m with Discord open, 3 messages sent\n\
          `Thu     30m` ████████████ 3 msgs\nToday: 30m left of today's goal"
      );
   }
}
