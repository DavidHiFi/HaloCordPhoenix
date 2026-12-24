//! Times, progress and the monitor's line, with no Sunbird calls, so they test on the host.

/// `ms` as `m:ss`, or `h:mm:ss` from an hour.
pub fn duration(ms: u64) -> String {
   let seconds = ms / 1000;
   let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
   if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Where the song is now: the spot the player last gave, moved on by the time since while it
/// plays, and never past its end.
pub fn position(at: u64, read: u64, now: u64, playing: bool, length: u64) -> u64 {
   let moved = if playing { at + now.saturating_sub(read) } else { at };
   if length > 0 { moved.min(length) } else { moved }
}

/// How far through the song, from 0 to 1.
#[expect(clippy::cast_precision_loss, reason = "a fraction for a bar")]
pub fn progress(position: u64, length: u64) -> f32 {
   if length == 0 { 0.0 } else { (position as f32 / length as f32).clamp(0.0, 1.0) }
}

/// The panel's one line: the song, then its artist, then the player when no progress bar names
/// it. One line, so the panel never clips a second one at a larger text size.
pub fn heading(title: &str, artist: &str, player: Option<&str>) -> String {
   [title, artist, player.unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// The label under the bar's end: the player, then the song's length.
pub fn end_label(length: &str, player: &str) -> String {
   if player.is_empty() { length.to_owned() } else { format!("{player} \u{b7} {length}") }
}

/// A length of time as `3h 12m`, `12m` or `40s`.
pub fn uptime(seconds: u64) -> String {
   let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
   if hours > 0 {
      format!("{hours}h {minutes:02}m")
   } else if minutes > 0 {
      format!("{minutes}m")
   } else {
      format!("{seconds}s")
   }
}

/// Memory in MB as `812 MB` or `1.4 GB`.
#[expect(clippy::cast_precision_loss, reason = "one decimal place")]
pub fn memory(mb: u64) -> String {
   if mb >= 1024 { format!("{:.1} GB", mb as f64 / 1024.0) } else { format!("{mb} MB") }
}

/// The monitor row's one line, as HaloCord's ping monitor: the voice server's ping in a
/// call, Discord's otherwise, then Discord's memory and how long it has run, like
/// "Ping 23 ms · 620 MB · up 9h 30m". One line, so the panel never clips a second one. Empty when
/// there is nothing to show.
pub fn monitor(ping: Option<(u64, bool)>, memory_mb: Option<u64>, uptime_s: Option<u64>) -> String {
   let mut parts = Vec::new();
   match ping {
      Some((ms, true)) => parts.push(format!("Ping {ms} ms (voice)")),
      Some((ms, false)) => parts.push(format!("Ping {ms} ms")),
      None => {},
   }
   if let Some(mb) = memory_mb {
      parts.push(memory(mb));
   }
   if let Some(seconds) = uptime_s {
      parts.push(format!("up {}", uptime(seconds)));
   }
   parts.join(" \u{b7} ")
}

/// The helper's port from a number setting; out of range is the default.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "range checked first")]
pub fn port(value: f64) -> u16 {
   if (1024.0..=65535.0).contains(&value) { value as u16 } else { 47836 }
}

/// How often to read the music, in milliseconds, from HaloCord's choices.
pub fn refresh_ms(choice: &str) -> u32 {
   match choice {
      "1000" => 1000,
      "5000" => 5000,
      _ => 2000,
   }
}

/// How long between reads of the helper: `every`, or at least ten seconds while it is silent.
pub fn helper_wait(every: u64, silent: bool) -> u64 {
   if silent { every.max(10_000) } else { every }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_silent_helper_is_asked_less() {
      assert_eq!(helper_wait(2000, false), 2000);
      assert_eq!(helper_wait(2000, true), 10_000);
      assert_eq!(helper_wait(20_000, true), 20_000);
   }

   #[test]
   fn times() {
      assert_eq!(duration(0), "0:00");
      assert_eq!(duration(61_500), "1:01");
      assert_eq!(duration(3_725_000), "1:02:05");
      assert_eq!(uptime(40), "40s");
      assert_eq!(uptime(720), "12m");
      assert_eq!(uptime(11_520), "3h 12m");
   }

   #[test]
   fn the_song_moves_on_while_it_plays() {
      assert_eq!(position(10_000, 1_000, 3_000, true, 200_000), 12_000);
      assert_eq!(position(10_000, 1_000, 3_000, false, 200_000), 10_000);
      assert_eq!(position(199_000, 1_000, 9_000, true, 200_000), 200_000);
      assert_eq!(position(5_000, 1_000, 2_000, true, 0), 6_000);
      assert!((progress(50, 200) - 0.25).abs() < f32::EPSILON);
      assert!(progress(1, 0).abs() < f32::EPSILON);
      assert!((progress(300, 200) - 1.0).abs() < f32::EPSILON);
   }

   #[test]
   fn lines() {
      assert_eq!(heading("Song", "A, B", None), "Song \u{b7} A, B");
      assert_eq!(heading("Song", "", Some("Strawberry")), "Song \u{b7} Strawberry");
      assert_eq!(heading("Song", "A", Some("")), "Song \u{b7} A");
      assert_eq!(end_label("3:15", "Spotify"), "Spotify \u{b7} 3:15");
      assert_eq!(end_label("3:15", ""), "3:15");
      assert_eq!(memory(812), "812 MB");
      assert_eq!(memory(1434), "1.4 GB");
      assert_eq!(monitor(Some((42, true)), Some(812), Some(11_520)), "Ping 42 ms (voice) \u{b7} 812 MB \u{b7} up 3h 12m");
      assert_eq!(monitor(Some((23, false)), Some(620), Some(34_200)), "Ping 23 ms \u{b7} 620 MB \u{b7} up 9h 30m");
      assert_eq!(monitor(Some((85, false)), None, None), "Ping 85 ms");
      assert_eq!(monitor(None, Some(2048), None), "2.0 GB");
      assert_eq!(monitor(None, None, None), "");
   }

   #[test]
   fn settings() {
      assert_eq!(port(47836.0), 47836);
      assert_eq!(port(80.0), 47836);
      assert_eq!(port(50000.0), 50000);
      assert_eq!(refresh_ms("1000"), 1000);
      assert_eq!(refresh_ms("x"), 2000);
   }
}
