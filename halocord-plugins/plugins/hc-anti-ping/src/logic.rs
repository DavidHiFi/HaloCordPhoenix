//! Pure parts of AntiPing, tested on the host.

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

/// Two id lists joined without duplicates, settings first.
#[must_use]
pub fn merged(first: &[u64], second: &[u64]) -> Vec<u64> {
   let mut out = first.to_vec();
   for id in second {
      if !out.contains(id) {
         out.push(*id);
      }
   }
   out
}

/// Adds `id` when missing and drops it when present, saying which happened.
#[must_use]
pub fn toggled(list: &[u64], id: u64) -> (Vec<u64>, bool) {
   if list.contains(&id) {
      (list.iter().copied().filter(|each| *each != id).collect(), false)
   } else {
      let mut next = list.to_vec();
      next.push(id);
      (next, true)
   }
}

/// The list back as setting text.
#[must_use]
pub fn format_ids(list: &[u64]) -> String {
   list.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")
}

/// Whether pings from this message always come through: the server or the
/// person is whitelisted, or they are a friend while that bypass is on. A
/// snooze outranks every bypass.
#[must_use]
pub fn bypassed(
   guild_whitelisted: bool,
   author_whitelisted: bool,
   friend: bool,
   snoozing: bool,
) -> bool {
   !snoozing && (guild_whitelisted || author_whitelisted || friend)
}

/// The mention ids left after hiding mentions of me.
#[must_use]
pub fn direct_after(mentions: &[u64], me: u64, hide: bool) -> Vec<u64> {
   if hide {
      mentions.iter().copied().filter(|id| *id != me).collect()
   } else {
      mentions.to_vec()
   }
}

/// The role ids left after hiding roles I have.
#[must_use]
pub fn roles_after(roles: &[u64], mine: &[u64], hide: bool) -> Vec<u64> {
   if hide {
      roles.iter().copied().filter(|id| !mine.contains(id)).collect()
   } else {
      roles.to_vec()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_and_formats_lists() {
      assert_eq!(parse_ids("1, 2\n3 x 2"), vec![1, 2, 3]);
      assert_eq!(format_ids(&[1, 2]), "1, 2");
      assert_eq!(merged(&[1, 2], &[2, 3]), vec![1, 2, 3]);
   }

   #[test]
   fn toggles_membership() {
      assert_eq!(toggled(&[1], 2), (vec![1, 2], true));
      assert_eq!(toggled(&[1, 2], 1), (vec![2], false));
   }

   #[test]
   fn bypass_rules() {
      assert!(bypassed(true, false, false, false));
      assert!(bypassed(false, true, false, false));
      assert!(bypassed(false, false, true, false));
      assert!(!bypassed(true, true, true, true));
      assert!(!bypassed(false, false, false, false));
   }

   #[test]
   fn hides_only_what_was_asked() {
      assert_eq!(direct_after(&[1, 2, 3], 2, true), vec![1, 3]);
      assert_eq!(direct_after(&[1, 2, 3], 2, false), vec![1, 2, 3]);
      assert_eq!(roles_after(&[7, 8, 9], &[8], true), vec![7, 9]);
      assert_eq!(roles_after(&[7, 8, 9], &[8], false), vec![7, 8, 9]);
   }
}
