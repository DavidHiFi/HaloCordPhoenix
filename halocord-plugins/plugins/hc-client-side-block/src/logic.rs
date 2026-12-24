//! Who to hide and where, with no Sunbird calls, so it tests on the host.

/// The ids in a setting: split on commas, spaces and newlines, blanks and
/// words that are not ids dropped, duplicates kept once.
#[must_use]
pub fn parse_ids(text: &str) -> Vec<u64> {
   let mut ids: Vec<u64> = Vec::new();
   for part in text.split(|ch: char| ch == ',' || ch.is_whitespace()) {
      let part = part.trim_matches(|ch| ch == '[' || ch == ']');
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

/// Whether the guild lists let hiding happen in this server: a blacklisted
/// server turns it off, and a non-empty whitelist turns it on only there.
/// DMs (no guild) always apply.
#[must_use]
pub fn guild_applies(guild: Option<u64>, blacklist: &[u64], whitelist: &[u64]) -> bool {
   match guild {
      None => true,
      Some(guild) => !blacklist.contains(&guild) && (whitelist.is_empty() || whitelist.contains(&guild)),
   }
}

/// Whether this person's messages should be hidden: they are on your list,
/// or you blocked them while blocked people are set to hide.
#[must_use]
pub fn should_hide(user: u64, blocked: &[u64], manual: &[u64], hide_blocked: bool) -> bool {
   manual.contains(&user) || (hide_blocked && blocked.contains(&user))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lists() {
      assert_eq!(parse_ids("[1, 2] 3"), vec![1, 2, 3]);
      assert_eq!(merged(&[1, 2], &[2, 3]), vec![1, 2, 3]);
      assert_eq!(toggled(&[1], 1), (Vec::<u64>::new(), false));
      assert_eq!(toggled(&[1], 2), (vec![1, 2], true));
   }

   #[test]
   fn guild_rules() {
      assert!(guild_applies(None, &[1], &[2]));
      assert!(guild_applies(Some(3), &[], &[]));
      assert!(!guild_applies(Some(1), &[1], &[]));
      assert!(guild_applies(Some(2), &[1], &[2]));
      assert!(!guild_applies(Some(3), &[], &[2]));
   }

   #[test]
   fn hide_rules() {
      assert!(should_hide(5, &[5], &[], true));
      assert!(!should_hide(5, &[5], &[], false));
      assert!(should_hide(5, &[], &[5], false));
      assert!(!should_hide(6, &[5], &[7], true));
   }
}
