//! Counts of who reacts to the account's messages, and where.

use std::collections::BTreeMap;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Counts {
   pub users:    BTreeMap<u64, u64>,
   pub channels: BTreeMap<u64, u64>,
}

impl Counts {
   pub fn add(&mut self, user: u64, channel: u64) {
      *self.users.entry(user).or_default() += 1;
      *self.channels.entry(channel).or_default() += 1;
   }

   pub fn remove(&mut self, user: u64, channel: u64) {
      for (map, id) in [(&mut self.users, user), (&mut self.channels, channel)] {
         if let Some(count) = map.get_mut(&id) {
            *count -= 1;
            if *count == 0 {
               map.remove(&id);
            }
         }
      }
   }

   pub fn encode(&self) -> String {
      let map = |map: &BTreeMap<u64, u64>| {
         let rows: Vec<String> = map.iter().map(|(id, n)| format!("\"{id}\":{n}")).collect();
         format!("{{{}}}", rows.join(","))
      };
      format!("{{\"users\":{},\"channels\":{}}}", map(&self.users), map(&self.channels))
   }
}

/// Whether a reaction with `emoji` counts. An empty filter counts every emoji.
pub fn matches(emoji: &str, filter: &str) -> bool {
   let filter = filter.trim().trim_matches(':').to_lowercase();
   filter.is_empty() || emoji.to_lowercase().contains(&filter)
}

/// Highest first, ties by id, at most `top`.
pub fn ranked(map: &BTreeMap<u64, u64>, top: usize) -> Vec<(u64, u64)> {
   let mut rows: Vec<(u64, u64)> = map.iter().map(|(id, n)| (*id, *n)).collect();
   rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
   rows.truncate(top);
   rows
}

pub fn plural(count: u64, label: &str) -> String {
   let label = if label.trim().is_empty() { "reaction" } else { label.trim() };
   if count == 1 { format!("{count} {label}") } else { format!("{count} {label}s") }
}

pub fn report(counts: &Counts, top: usize, label: &str) -> String {
   if counts.users.is_empty() {
      return "Nothing counted yet.".to_owned();
   }
   let mut out = String::from("**Top reactors**\n");
   for (id, n) in ranked(&counts.users, top) {
      out.push_str(&format!("<@{id}>: {}\n", plural(n, label)));
   }
   out.push_str("**Top channels**\n");
   for (id, n) in ranked(&counts.channels, top) {
      out.push_str(&format!("<#{id}>: {}\n", plural(n, label)));
   }
   let more = counts.users.len().saturating_sub(top);
   if more > 0 {
      out.push_str(&format!("…and {more} more"));
   }
   out.trim_end().to_owned()
}

/// What a notification says about everyone who reacted with one emoji since the last.
pub fn notice(emoji: &str, first: Option<&str>, count: usize) -> String {
   if count > 1 {
      format!("You received {count} reactions of {emoji}")
   } else {
      format!("{} reacted with {emoji} to your message", first.unwrap_or("Someone"))
   }
}

#[cfg(test)]
mod tests {
   #[test]
   fn words_a_notice() {
      assert_eq!(notice("🔥", Some("sam"), 1), "sam reacted with 🔥 to your message");
      assert_eq!(notice("🔥", None, 1), "Someone reacted with 🔥 to your message");
      assert_eq!(notice("🔥", Some("sam"), 3), "You received 3 reactions of 🔥");
   }

   use super::*;

   #[test]
   fn add_remove_encode() {
      let mut counts = Counts::default();
      counts.add(1, 9);
      counts.add(1, 9);
      counts.add(2, 8);
      counts.remove(2, 8);
      counts.remove(3, 7);
      assert_eq!(counts.encode(), r#"{"users":{"1":2},"channels":{"9":2}}"#);
   }

   #[test]
   fn filter() {
      assert!(matches("skull", ""));
      assert!(matches("SkullCry", ":skull:"));
      assert!(!matches("heart", "skull"));
   }

   #[test]
   fn ranks_and_reports() {
      let mut counts = Counts::default();
      counts.add(5, 1);
      counts.add(6, 1);
      counts.add(6, 2);
      assert_eq!(ranked(&counts.users, 1), vec![(6, 2)]);
      assert_eq!(
         report(&counts, 1, "skull"),
         "**Top reactors**\n<@6>: 2 skulls\n**Top channels**\n<#1>: 2 skulls\n…and 1 more"
      );
      assert_eq!(plural(1, ""), "1 reaction");
   }
}
