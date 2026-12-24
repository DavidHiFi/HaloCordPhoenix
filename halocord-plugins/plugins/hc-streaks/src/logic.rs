//! Streak rules from Equicord's Streaks, kept free of the host so they test on
//! the machine.

/// Days a streak needs for each colour, highest first, as the original's
/// thresholds.
pub const THRESHOLDS: [u64; 6] = [100, 60, 45, 30, 14, 7];

/// The colour of a streak one side has not kept up today.
pub const IDLE: &str = "#9ca3af";

/// One streak as the Streaks API sends it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Streak {
   pub user_a:       u64,
   pub user_b:       u64,
   pub count:        u64,
   pub today_date:   Option<String>,
   pub a_today:      bool,
   pub b_today:      bool,
   pub zone_a:       Option<String>,
   pub zone_b:       Option<String>,
   pub zone_a_known: bool,
   pub zone_b_known: bool,
   pub a_activity:   Option<String>,
   pub b_activity:   Option<String>,
   pub a_today_date: Option<String>,
   pub b_today_date: Option<String>,
}

impl Streak {
   /// The other person in the streak, seen from `me`.
   #[must_use]
   pub fn other(&self, me: u64) -> u64 {
      if self.user_a == me {
         self.user_b
      } else {
         self.user_a
      }
   }

   /// The zone a side keeps its days in, as reported or blank.
   #[must_use]
   pub fn zone(&self, side_a: bool) -> Option<&str> {
      let zone = if side_a { &self.zone_a } else { &self.zone_b };
      zone.as_deref().filter(|zone| !zone.is_empty())
   }

   /// The zones the backfill reads each side's day in, falling back as the
   /// original does.
   #[must_use]
   pub fn backfill_zones<'a>(&'a self, me: u64, local: &'a str) -> (&'a str, &'a str) {
      let me_a = self.user_a == me;
      let a = self
         .zone(true)
         .or_else(|| if me_a { Some(local) } else { self.zone(false) });
      let b = self
         .zone(false)
         .or_else(|| if me_a { self.zone(true) } else { Some(local) });
      (a.unwrap_or(local), b.unwrap_or(local))
   }

   /// Whether a side's last activity is already today.
   #[must_use]
   pub fn has_activity(&self, side_a: bool, today: &str) -> bool {
      let activity = if side_a {
         &self.a_activity
      } else {
         &self.b_activity
      };
      activity
         .as_deref()
         .is_some_and(|date| !date.is_empty() && date == today)
   }

   /// Whether a side has sent a message today, `today` read in that side's
   /// zone.
   #[must_use]
   pub fn sent_today(&self, side_a: bool, today: &str) -> bool {
      let activity = if side_a {
         &self.a_activity
      } else {
         &self.b_activity
      };
      if let Some(date) = activity.as_deref().filter(|date| !date.is_empty()) {
         return date == today;
      }
      let flag = if side_a { self.a_today } else { self.b_today };
      let reported = if side_a {
         &self.a_today_date
      } else {
         &self.b_today_date
      };
      let date = reported
         .as_deref()
         .filter(|date| !date.is_empty())
         .or(self.today_date.as_deref());
      flag && date == Some(today)
   }

   /// Whether this side's zone still has to reach the API.
   #[must_use]
   pub fn needs_zone(&self, side_a: bool, mine: &str) -> bool {
      let known = if side_a {
         self.zone_a_known
      } else {
         self.zone_b_known
      };
      !known || self.zone(side_a) != Some(mine)
   }
}

/// The setting's colour for `count` days, from `colors` ordered elite first and
/// default last.
#[must_use]
pub fn tier<'a>(count: u64, colors: &[&'a str; 7]) -> &'a str {
   THRESHOLDS
      .iter()
      .position(|&days| count >= days)
      .map_or(colors[6], |at| colors[at])
}

/// `#rgb` or `#rrggbb` as opaque ARGB.
#[must_use]
pub fn argb(color: &str) -> Option<u32> {
   let hex = color.trim().strip_prefix('#')?;
   let wide = match hex.len() {
      3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
      6 => hex.to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&wide, 16)
      .ok()
      .map(|rgb| 0xFF00_0000 | rgb)
}

/// The `code` query value of the authorize redirect, still URL-encoded for the
/// next request.
#[must_use]
pub fn code(location: &str) -> Option<String> {
   let query = location.split_once('?')?.1.split('#').next()?;
   query
      .split('&')
      .filter_map(|pair| pair.split_once('='))
      .find(|(name, _)| *name == "code")
      .map(|(_, value)| value.to_owned())
      .filter(|value| !value.is_empty())
}

/// `YYYY-MM-DD`, the API's day format.
#[must_use]
pub fn day(year: i64, month: u32, date: u32) -> String {
   format!("{year:04}-{month:02}-{date:02}")
}

#[cfg(test)]
mod tests {
   use super::*;

   const COLORS: [&str; 7] = ["e", "d", "p", "g", "s", "b", "x"];

   fn streak() -> Streak {
      Streak {
         user_a: 1,
         user_b: 2,
         count: 3,
         ..Streak::default()
      }
   }

   #[test]
   fn tiers_follow_the_thresholds() {
      assert_eq!(tier(1, &COLORS), "x");
      assert_eq!(tier(6, &COLORS), "x");
      assert_eq!(tier(7, &COLORS), "b");
      assert_eq!(tier(14, &COLORS), "s");
      assert_eq!(tier(30, &COLORS), "g");
      assert_eq!(tier(45, &COLORS), "p");
      assert_eq!(tier(60, &COLORS), "d");
      assert_eq!(tier(99, &COLORS), "d");
      assert_eq!(tier(100, &COLORS), "e");
   }

   #[test]
   fn sent_today_prefers_activity() {
      let mut s = streak();
      s.a_activity = Some("2026-12-11".into());
      s.a_today = false;
      assert!(s.sent_today(true, "2026-12-11"));
      assert!(!s.sent_today(true, "2026-12-12"));
      s.b_today = true;
      s.today_date = Some("2026-12-11".into());
      assert!(s.sent_today(false, "2026-12-11"));
      s.b_today_date = Some("2026-12-10".into());
      assert!(!s.sent_today(false, "2026-12-11"));
      s.b_today = false;
      s.b_today_date = None;
      assert!(!s.sent_today(false, "2026-12-11"));
      s.a_activity = Some(String::new());
      assert!(!s.sent_today(true, "2026-12-11"));
   }

   #[test]
   fn zones_fall_back() {
      let mut s = streak();
      assert_eq!(
         s.backfill_zones(1, "Local/Zone"),
         ("Local/Zone", "Local/Zone")
      );
      s.zone_a = Some("Europe/Paris".into());
      assert_eq!(
         s.backfill_zones(2, "Local/Zone"),
         ("Europe/Paris", "Local/Zone")
      );
      assert_eq!(
         s.backfill_zones(1, "Local/Zone"),
         ("Europe/Paris", "Europe/Paris")
      );
      assert!(s.needs_zone(true, "Europe/Paris"));
      s.zone_a_known = true;
      assert!(!s.needs_zone(true, "Europe/Paris"));
      assert!(s.needs_zone(true, "Asia/Tokyo"));
      assert_eq!(s.other(1), 2);
      assert_eq!(s.other(2), 1);
   }

   #[test]
   fn small_helpers() {
      assert_eq!(argb("#9ca3af"), Some(0xFF9C_A3AF));
      assert_eq!(argb("#abc"), Some(0xFFAA_BBCC));
      assert_eq!(argb("red"), None);
      assert_eq!(
         code("https://x/api/authorize?code=ab%2Fc&state=1").as_deref(),
         Some("ab%2Fc")
      );
      assert_eq!(code("https://x/api/authorize?error=denied"), None);
      assert_eq!(day(2026, 1, 5), "2026-01-05");
   }
}
