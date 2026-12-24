//! The batching and labels of the voice tools, with no Sunbird calls.

/// The rows of the Voice Tools submenu, in order.
pub const ROWS: [&str; 7] = [
   "Mention all Users",
   "Disconnect all",
   "Mute all",
   "Unmute all",
   "Deafen all",
   "Undeafen all",
   "Move all",
];

/// What a submenu row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
   Mention,
   /// Patches every member but you with this body.
   Patch(&'static str),
   Move,
}

#[must_use]
pub fn tool(row: u32) -> Option<Tool> {
   Some(match row {
      0 => Tool::Mention,
      1 => Tool::Patch(r#"{"channel_id":null}"#),
      2 => Tool::Patch(r#"{"mute":true}"#),
      3 => Tool::Patch(r#"{"mute":false}"#),
      4 => Tool::Patch(r#"{"deaf":true}"#),
      5 => Tool::Patch(r#"{"deaf":false}"#),
      6 => Tool::Move,
      _ => return None,
   })
}

/// The move body, which moves you too.
#[must_use]
pub fn move_body(channel: u64) -> String {
   format!(r#"{{"channel_id":"{channel}"}}"#)
}

/// Whether to pause after action `index` (0-based) of `total`, as the original
/// does after every `wait_after`th action, but never after the last.
#[must_use]
pub fn pause_after(index: usize, total: usize, wait_after: f64) -> bool {
   let every = clamp(wait_after, 1.0, 20.0) as usize;
   index + 1 < total && index.is_multiple_of(every)
}

/// The pause between batches, in milliseconds.
#[must_use]
pub fn pause_ms(wait_seconds: f64) -> u32 {
   let seconds = if wait_seconds.is_finite() {
      wait_seconds.clamp(1.0, 10.0)
   } else {
      1.0
   };
   (seconds * 1000.0).round() as u32
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
   if value.is_finite() {
      value.round().clamp(low, high)
   } else {
      low
   }
}

/// The mentions to put in the composer, without you and without repeats.
#[must_use]
pub fn mentions(users: &[u64], me: Option<u64>) -> Option<String> {
   let mut seen = Vec::with_capacity(users.len());
   for &user in users {
      if Some(user) != me && !seen.contains(&user) {
         seen.push(user);
      }
   }
   if seen.is_empty() {
      return None;
   }
   let list: Vec<String> = seen.iter().map(|user| format!("<@{user}>")).collect();
   Some(format!("{} ", list.join(" ")))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn rows_map_to_tools() {
      assert_eq!(tool(0), Some(Tool::Mention));
      assert_eq!(tool(1), Some(Tool::Patch(r#"{"channel_id":null}"#)));
      assert_eq!(tool(6), Some(Tool::Move));
      assert_eq!(tool(7), None);
      assert_eq!(ROWS.len(), 7);
   }

   #[test]
   fn pauses_like_the_original() {
      let paused: Vec<usize> = (0..12).filter(|&i| pause_after(i, 12, 5.0)).collect();
      assert_eq!(paused, vec![0, 5, 10]);
      assert!(!pause_after(0, 1, 5.0));
      assert!(pause_after(3, 9, 0.0));
      assert_eq!(pause_ms(2.0), 2000);
      assert_eq!(pause_ms(1.5), 1500);
      assert_eq!(pause_ms(f64::NAN), 1000);
      assert_eq!(pause_ms(99.0), 10_000);
   }

   #[test]
   fn mentions_skip_me_and_repeats() {
      assert_eq!(
         mentions(&[1, 2, 2, 3], Some(2)),
         Some("<@1> <@3> ".to_owned())
      );
      assert_eq!(mentions(&[2], Some(2)), None);
      assert_eq!(move_body(7), r#"{"channel_id":"7"}"#);
   }
}
