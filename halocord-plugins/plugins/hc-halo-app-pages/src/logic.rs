//! Numbers for the Performance and Caches pages, with no Sunbird calls, so they test on the host.

use std::collections::VecDeque;

/// A byte count in plain words, like 1.5 MB.
#[must_use]
pub fn bytes(count: u64) -> String {
   const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
   let mut value = count as f64;
   let mut unit = 0;
   while value >= 1024.0 && unit < UNITS.len() - 1 {
      value /= 1024.0;
      unit += 1;
   }
   if unit == 0 { format!("{count} bytes") } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// A count with thousands separated, like 12,345.
#[must_use]
pub fn count(number: u64) -> String {
   let digits = number.to_string();
   let mut out = String::new();
   for (index, digit) in digits.chars().enumerate() {
      if index > 0 && (digits.len() - index) % 3 == 0 {
         out.push(',');
      }
      out.push(digit);
   }
   out
}

/// Times things happened, kept for the last minute.
#[derive(Debug, Default)]
pub struct Minute {
   times: VecDeque<u64>,
}

impl Minute {
   pub fn add(&mut self, at: u64) {
      self.times.push_back(at);
      self.trim(at);
   }

   /// How many happened in the minute before `now`.
   pub fn count(&mut self, now: u64) -> usize {
      self.trim(now);
      self.times.len()
   }

   fn trim(&mut self, now: u64) {
      while self.times.front().is_some_and(|at| now.saturating_sub(*at) > 60_000) {
         self.times.pop_front();
      }
      // A day's burst could grow without end; a minute never needs more.
      while self.times.len() > 100_000 {
         self.times.pop_front();
      }
   }
}

/// The plain name of one of Phoenix's cache tables.
#[must_use]
pub fn table_name(table: &str) -> &str {
   match table {
      "messages" => "Messages",
      "message_channels" => "Message lists",
      "users" => "People",
      "members" => "Server members",
      "channels" => "Channels",
      "channel_access" => "Channel access",
      "channel_topics" => "Channel topics",
      "guilds" => "Servers",
      "guild_emojis" => "Server emoji",
      "guild_stickers" => "Server stickers",
      "relationships" => "Friends and requests",
      "read_states" => "Read marks",
      "drafts" => "Drafts",
      "user_guild_settings" => "Notification settings",
      other => other,
   }
}

/// A key and number from one of Phoenix's own reports as a line, sizes in bytes written as such.
#[must_use]
pub fn report_line(key: &str, number: f64) -> String {
   let lower = key.to_lowercase();
   let is_bytes = lower.ends_with("bytes") || lower.ends_with("_size") || lower.ends_with("budget");
   if is_bytes && number >= 0.0 && number.fract() == 0.0 && number < 1e18 {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole, non-negative and in range")]
      let whole = number as u64;
      return format!("{key}: {}", bytes(whole));
   }
   if number.fract() == 0.0 && number.abs() < 1e15 {
      format!("{key}: {number:.0}")
   } else {
      format!("{key}: {number:.2}")
   }
}

/// Whether Sunbird's version names a build whose command runner runs commands inside Discord's
/// runtime (loader patch #12; its versions end in `-halo` or `-halo<n>`). Elsewhere a command that
/// starts a Discord task on its first poll can panic Phoenix.
#[must_use]
pub fn private_build(version: &str) -> bool {
   version.rsplit('-').next().is_some_and(|last| {
      last.strip_prefix("halo").is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sizes() {
      assert_eq!(bytes(512), "512 bytes");
      assert_eq!(bytes(1536), "1.5 KB");
      assert_eq!(bytes(15 * 1024 * 1024), "15.0 MB");
   }

   #[test]
   fn counts() {
      assert_eq!(count(4_871), "4,871");
      assert_eq!(count(7), "7");
   }

   #[test]
   fn a_minute_of_events() {
      let mut minute = Minute::default();
      minute.add(1_000);
      minute.add(30_000);
      minute.add(61_500);
      assert_eq!(minute.count(61_500), 2);
      assert_eq!(minute.count(200_000), 0);
   }

   #[test]
   fn report_lines() {
      assert_eq!(report_line("disk_large_bytes", 2048.0), "disk_large_bytes: 2.0 KB");
      assert_eq!(report_line("reconnects", 3.0), "reconnects: 3");
      assert_eq!(report_line("send_loss_percent", 0.25), "send_loss_percent: 0.25");
      assert_eq!(table_name("members"), "Server members");
      assert_eq!(table_name("odd"), "odd");
   }

   #[test]
   fn private_build_only_for_patched_versions() {
      assert!(private_build("2026.12.10.1147-771cf46b-halo"));
      assert!(private_build("2026.12.10.0000-halo1"));
      assert!(!private_build("2026.12.10.1147-771cf46b9"));
      assert!(!private_build("0.8.1"));
      assert!(!private_build(""));
   }
}
