//! When to go idle, and how an outgoing presence changes to match.

/// How often to look for input while idle, in seconds.
pub const BACK_CHECK: u64 = 15;

/// The idle timeout in seconds, or none when auto-idle is off. The slider runs 0 to 60 minutes.
#[must_use]
pub fn timeout_secs(minutes: f64) -> Option<u64> {
   if !minutes.is_finite() || minutes <= 0.0 {
      return None;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1 to 3600 seconds")]
   let secs = (minutes.min(60.0) * 60.0).round().max(1.0) as u64;
   Some(secs)
}

/// What the loop does next while online: go idle now, or wait this many seconds.
#[must_use]
pub fn online_step(timeout: u64, since_input: u64) -> Option<u64> {
   (since_input < timeout).then(|| timeout - since_input)
}

/// Whether the person came back while idle: some input within the last check.
#[must_use]
pub const fn came_back(since_input: u64) -> bool {
   since_input < BACK_CHECK
}

/// A presence being sent: its status and whether it says the person is away.
#[derive(Debug, PartialEq, Eq)]
pub struct Presence {
   pub status: String,
   pub afk:    bool,
}

/// The presence to send in place of `sent` when it disagrees with `idle`, the state this plugin
/// keeps, or none to send it as it is. `chosen` is the status the person picked themselves.
#[must_use]
pub fn fix(sent: &Presence, idle: bool, chosen: &str) -> Option<Presence> {
   if sent.status == "invisible" || sent.afk == idle {
      return None;
   }
   let status = match (idle, sent.status.as_str()) {
      (true, "online") => "idle".to_owned(),
      (false, "idle") => chosen.to_owned(),
      (_, other) => other.to_owned(),
   };
   Some(Presence { status, afk: idle })
}

/// The status someone picked, read from a presence Discord sends while not away.
#[must_use]
pub fn chosen(sent: &Presence) -> Option<&str> {
   (!sent.afk).then_some(sent.status.as_str())
}

#[cfg(test)]
mod tests {
   use super::*;

   fn presence(status: &str, afk: bool) -> Presence {
      Presence { status: status.to_owned(), afk }
   }

   #[test]
   fn reads_the_slider() {
      assert_eq!(timeout_secs(0.0), None);
      assert_eq!(timeout_secs(10.0), Some(600));
      assert_eq!(timeout_secs(90.0), Some(3600));
      assert_eq!(timeout_secs(0.001), Some(1));
      assert_eq!(timeout_secs(f64::NAN), None);
   }

   #[test]
   fn waits_out_the_rest_of_the_timeout() {
      assert_eq!(online_step(600, 100), Some(500));
      assert_eq!(online_step(600, 600), None);
      assert!(came_back(3));
      assert!(!came_back(40));
   }

   #[test]
   fn keeps_discord_online_before_the_timeout() {
      let fixed = fix(&presence("idle", true), false, "online");
      assert_eq!(fixed, Some(presence("online", false)));
      assert_eq!(fix(&presence("dnd", true), false, "dnd"), Some(presence("dnd", false)));
   }

   #[test]
   fn keeps_idle_until_confirmed() {
      assert_eq!(fix(&presence("online", false), true, "online"), Some(presence("idle", true)));
      assert_eq!(fix(&presence("idle", true), true, "online"), None);
   }

   #[test]
   fn leaves_picked_idle_and_invisible_alone() {
      assert_eq!(fix(&presence("idle", false), false, "idle"), None);
      assert_eq!(fix(&presence("invisible", true), false, "online"), None);
      assert_eq!(chosen(&presence("idle", false)), Some("idle"));
      assert_eq!(chosen(&presence("idle", true)), None);
   }
}
