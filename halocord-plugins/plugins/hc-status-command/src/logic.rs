//! Pure pieces of Status Command: reading a duration like "1h 30m", checking
//! a status name, and keeping the pending revert in one saved line.

/// The statuses `/status` offers, as Discord spells them.
pub const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];

/// Whether `text` names a status `/status` can set, spelled any way round.
#[must_use]
pub fn status_of(text: &str) -> Option<&'static str> {
   let lower = text.trim().to_ascii_lowercase();
   STATUSES.iter().find(|status| **status == lower).copied()
}

/// Milliseconds in a duration like "30s", "1h30m" or "2d", or none when the
/// text holds no number-and-unit pair at all. Spaces are ignored, as the
/// original allowed, and a trailing word with no unit makes it invalid only
/// when nothing parsed.
#[must_use]
pub fn parse_duration(text: &str) -> Option<u64> {
   let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
   let bytes = clean.as_bytes();
   let mut total: u64 = 0;
   let mut at = 0;
   let mut found = false;
   while at < bytes.len() {
      let start = at;
      while at < bytes.len() && bytes[at].is_ascii_digit() {
         at += 1;
      }
      if at == start || at >= bytes.len() {
         return None;
      }
      let value: u64 = clean[start..at].parse().ok()?;
      let unit = bytes[at].to_ascii_lowercase();
      at += 1;
      let each = match unit {
         b's' => 1_000,
         b'm' => 60_000,
         b'h' => 3_600_000,
         b'd' => 86_400_000,
         _ => return None,
      };
      total = total.checked_add(value.checked_mul(each)?)?;
      found = true;
   }
   found.then_some(total)
}

/// A pending revert: put `original` back when `revert_at` (ms since 1970)
/// passes, for the account that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revert {
   pub revert_at: u64,
   pub original:  String,
   pub user:      u64,
}

/// The saved line for a revert: `revert_at|original|user`.
#[must_use]
pub fn encode(revert: &Revert) -> String {
   format!("{}|{}|{}", revert.revert_at, revert.original, revert.user)
}

/// Reads a saved line back, or none when it is not one.
#[must_use]
pub fn decode(text: &str) -> Option<Revert> {
   let mut parts = text.trim().split('|');
   let revert_at: u64 = parts.next()?.parse().ok()?;
   let original = status_of(parts.next()?)?;
   let user: u64 = parts.next()?.parse().ok()?;
   if parts.next().is_some() {
      return None;
   }
   Some(Revert {
      revert_at,
      original: original.to_owned(),
      user,
   })
}

/// Whether a saved revert is due at `now`.
#[must_use]
pub fn due(revert: &Revert, now: u64) -> bool {
   now >= revert.revert_at
}

/// How a notice about `status` reads, for toasts.
#[must_use]
pub fn label(status: &str) -> &'static str {
   match status {
      "online" => "Online",
      "idle" => "Idle",
      "dnd" => "Do Not Disturb",
      "invisible" => "Invisible",
      _ => "your status",
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn durations_parse_like_the_original() {
      assert_eq!(parse_duration("30s"), Some(30_000));
      assert_eq!(parse_duration("10m"), Some(600_000));
      assert_eq!(parse_duration("1h"), Some(3_600_000));
      assert_eq!(parse_duration("1h30m"), Some(5_400_000));
      assert_eq!(parse_duration("1h 30m"), Some(5_400_000));
      assert_eq!(parse_duration("2d"), Some(172_800_000));
      assert_eq!(parse_duration("900s"), Some(900_000));
      assert_eq!(parse_duration("1H"), Some(3_600_000));
      for bad in ["", "soon", "5", "h", "5x", "1h later", "-5m"] {
         assert_eq!(parse_duration(bad), None, "{bad}");
      }
   }

   #[test]
   fn statuses_match_case_insensitively() {
      assert_eq!(status_of("online"), Some("online"));
      assert_eq!(status_of("DND"), Some("dnd"));
      assert_eq!(status_of(" Invisible "), Some("invisible"));
      assert_eq!(status_of("busy"), None);
      assert_eq!(status_of(""), None);
   }

   #[test]
   fn reverts_round_trip() {
      let revert = Revert {
         revert_at: 1_700_000_000_000,
         original: "idle".into(),
         user: 42,
      };
      assert_eq!(decode(&encode(&revert)), Some(revert));
      for bad in ["", "1|idle", "x|idle|42", "1|busy|42", "1|idle|x", "1|idle|42|9"] {
         assert_eq!(decode(bad), None, "{bad}");
      }
      let revert = Revert {
         revert_at: 500,
         original: "online".into(),
         user: 1,
      };
      assert!(!due(&revert, 499));
      assert!(due(&revert, 500));
   }
}
