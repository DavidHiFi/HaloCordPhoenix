//! Pure parts of AntiGroup, tested on the host.

/// The ids in a setting: split on commas, spaces and newlines, blanks and
/// words that are not ids dropped, duplicates kept once.
#[must_use]
pub fn parse_ids(text: &str) -> Vec<u64> {
   let mut ids: Vec<u64> = Vec::new();
   for part in text.split(|ch: char| ch == ',' || ch.is_whitespace()) {
      if let Ok(id) = part.parse::<u64>()
         && !ids.contains(&id)
      {
         ids.push(id);
      }
   }
   ids
}

/// Whether a new channel is a group chat someone else added you to, with
/// nobody allowed in the whitelist: the owner counts, and so does every
/// person already in the chat.
#[must_use]
pub fn should_leave(
   kind: u64,
   owner: Option<u64>,
   me: Option<u64>,
   recipients: &[u64],
   whitelist: &[u64],
) -> bool {
   kind == 3
      && owner.is_some()
      && owner != me
      && !owner.is_some_and(|owner| whitelist.contains(&owner))
      && !recipients.iter().any(|person| whitelist.contains(person))
}

/// The leave wait in milliseconds, kept inside the original 100 to 10000.
#[must_use]
pub fn delay_ms(seconds: f64) -> u32 {
   if seconds.is_finite() {
      ((seconds * 1000.0) as i64).clamp(100, 10_000) as u32
   } else {
      1000
   }
}

/// `text` as a quoted JSON string, for handing back to Discord.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if ch.is_control() => {
            out.push_str(&format!("\\u{:04x}", u32::from(ch)));
         },
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_id_lists() {
      assert_eq!(parse_ids("1, 2 3\n4,,x,2"), vec![1, 2, 3, 4]);
      assert_eq!(parse_ids(""), Vec::<u64>::new());
   }

   #[test]
   fn leaves_groups_someone_else_made() {
      assert!(should_leave(3, Some(9), Some(1), &[1, 9], &[]));
   }

   #[test]
   fn keeps_own_and_whitelisted_groups() {
      assert!(!should_leave(3, Some(1), Some(1), &[1, 9], &[]));
      assert!(!should_leave(3, Some(9), Some(1), &[1, 9], &[9]));
      assert!(!should_leave(3, Some(8), Some(1), &[1, 9], &[9]));
      assert!(!should_leave(1, Some(9), Some(1), &[1, 9], &[]));
      assert!(!should_leave(3, None, Some(1), &[1, 9], &[]));
   }

   #[test]
   fn clamps_the_wait() {
      assert_eq!(delay_ms(1.0), 1000);
      assert_eq!(delay_ms(0.01), 100);
      assert_eq!(delay_ms(60.0), 10_000);
      assert_eq!(delay_ms(f64::NAN), 1000);
   }
}
