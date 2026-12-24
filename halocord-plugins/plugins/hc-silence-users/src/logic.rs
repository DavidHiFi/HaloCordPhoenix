use std::collections::HashSet;

/// The most people the list may hold, so a pasted wall of text cannot grow memory without end.
pub const MAX_IDS: usize = 1000;

/// User ids from a comma, space or line separated setting. Anything that is not a number is skipped.
pub fn ids(setting: &str) -> HashSet<u64> {
   setting
      .split(|ch: char| ch == ',' || ch.is_whitespace())
      .filter_map(|id| id.trim().trim_start_matches("<@").trim_end_matches('>').parse().ok())
      .take(MAX_IDS)
      .collect()
}

#[cfg(test)]
mod tests {
   use super::ids;

   #[test]
   fn parses_lists() {
      let got = ids("1, 2,3\n<@4>  nope ,");
      assert_eq!(got.len(), 4);
      assert!(got.contains(&4));
   }

   #[test]
   fn empty() {
      assert!(ids("").is_empty());
      assert!(ids(" , ").is_empty());
   }
}
