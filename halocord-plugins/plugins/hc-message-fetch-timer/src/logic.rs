//! Timing text and colours for the fetch timer. No host calls, so it tests on the host.

/// `850ms`, or whole seconds (`2s`) when milliseconds are off; nothing when that rounds to `0s`.
#[must_use]
pub fn took(ms: u64, show_ms: bool) -> Option<String> {
   if show_ms {
      return Some(format!("{ms}ms"));
   }
   let seconds = (ms + 500) / 1000;
   (seconds > 0).then(|| format!("{seconds}s"))
}

/// How long ago, in the largest whole unit: `2 minutes ago`, or `just now`.
#[must_use]
pub fn ago(ms: u64) -> String {
   let seconds = ms / 1000;
   for (size, unit) in [(86_400, "day"), (3_600, "hour"), (60, "minute")] {
      let count = seconds / size;
      if count > 0 {
         return format!("{count} {unit}{} ago", if count > 1 { "s" } else { "" });
      }
   }
   "just now".to_owned()
}

/// `#rgb`, `#rrggbb` or `#aarrggbb` as ARGB.
#[must_use]
pub fn color(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let value = u32::from_str_radix(hex, 16).ok()?;
   match hex.len() {
      3 => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         Some(0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
      },
      6 => Some(0xFF00_0000 | value),
      8 => Some(value),
      _ => None,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn times() {
      assert_eq!(took(850, true).unwrap(), "850ms");
      assert_eq!(took(1_600, false).unwrap(), "2s");
      assert_eq!(took(400, false), None);
   }

   #[test]
   fn ages() {
      assert_eq!(ago(59_000), "just now");
      assert_eq!(ago(60_000), "1 minute ago");
      assert_eq!(ago(2 * 86_400_000), "2 days ago");
   }

   #[test]
   fn colors() {
      assert_eq!(color("#00d166"), Some(0xFF00_D166));
   }
}
