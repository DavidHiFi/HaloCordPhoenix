//! The servers to walk through, what each card says, and the tally at the end.

use std::collections::HashMap;

/// Discord's epoch, the first millisecond of 2015.
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;

pub struct Server {
   pub name:    String,
   pub owner:   Option<u64>,
   pub members: Option<u64>,
}

#[derive(Default)]
pub struct Servers {
   servers: HashMap<u64, Server>,
}

impl Servers {
   pub fn clear(&mut self) {
      self.servers.clear();
   }

   pub fn put(&mut self, id: u64, server: Server) {
      self.servers.insert(id, server);
   }

   pub fn forget(&mut self, id: u64) {
      self.servers.remove(&id);
   }

   /// The servers you can leave, by name, starting from `first` when it is one of them.
   pub fn queue(&self, me: u64, first: Option<u64>) -> Vec<(u64, String, Option<u64>)> {
      let mut queue: Vec<(u64, String, Option<u64>)> = self
         .servers
         .iter()
         .filter(|(_, server)| server.owner != Some(me))
         .map(|(&id, server)| (id, server.name.clone(), server.members))
         .collect();
      queue.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
      if let Some(at) = first.and_then(|first| queue.iter().position(|row| row.0 == first)) {
         queue.rotate_left(at);
      }
      queue
   }
}

/// The smallest message id sent at `ms`, for searching from a date on.
pub fn snowflake_at(ms: u64) -> u64 {
   ms.saturating_sub(DISCORD_EPOCH_MS) << 22
}

pub fn week_ago(now_ms: u64) -> u64 {
   snowflake_at(now_ms.saturating_sub(WEEK_MS))
}

fn count(value: Option<u64>) -> String {
   value.map_or_else(|| "?".to_owned(), |value| value.to_string())
}

/// The card text under the server's name. A count Discord would not give shows as `?`.
pub fn card(members: Option<u64>, total: Option<u64>, recent: Option<u64>) -> String {
   let mut lines = vec![
      format!("{} messages from you", count(total)),
      format!("{} of them in the past week", count(recent)),
   ];
   if let Some(members) = members {
      lines.push(format!("{members} members"));
   }
   lines.join("\n")
}

#[derive(Default)]
pub struct Tally {
   pub kept:   usize,
   pub left:   Vec<String>,
   pub failed: Vec<String>,
}

impl Tally {
   pub fn summary(&self, stopped: bool) -> String {
      let mut text = format!(
         "Server Pruner: kept {}, left {}{}.",
         self.kept,
         self.left.len(),
         if stopped { ", stopped early" } else { "" }
      );
      if !self.left.is_empty() {
         text.push_str(&format!("\nLeft: {}", self.left.join(", ")));
      }
      if !self.failed.is_empty() {
         text.push_str(&format!("\nCould not leave: {}", self.failed.join(", ")));
      }
      text
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn server(name: &str, owner: Option<u64>) -> Server {
      Server { name: name.to_owned(), owner, members: Some(5) }
   }

   #[test]
   fn queue_skips_owned_and_starts_where_asked() {
      let mut servers = Servers::default();
      servers.put(3, server("charlie", None));
      servers.put(1, server("Alpha", Some(9)));
      servers.put(2, server("bravo", Some(7)));
      servers.put(4, server("Delta", None));
      let ids: Vec<u64> = servers.queue(7, None).iter().map(|row| row.0).collect();
      assert_eq!(ids, vec![1, 3, 4]);
      let ids: Vec<u64> = servers.queue(7, Some(3)).iter().map(|row| row.0).collect();
      assert_eq!(ids, vec![3, 4, 1]);
      let ids: Vec<u64> = servers.queue(7, Some(2)).iter().map(|row| row.0).collect();
      assert_eq!(ids, vec![1, 3, 4]);
   }

   #[test]
   fn snowflakes_from_dates() {
      assert_eq!(snowflake_at(DISCORD_EPOCH_MS), 0);
      assert_eq!(snowflake_at(DISCORD_EPOCH_MS + 1), 1 << 22);
      assert_eq!(snowflake_at(5), 0);
      assert_eq!(week_ago(DISCORD_EPOCH_MS + WEEK_MS + 2), 2 << 22);
   }

   #[test]
   fn card_and_summary() {
      assert_eq!(
         card(Some(40), Some(12), None),
         "12 messages from you\n? of them in the past week\n40 members"
      );
      let tally = Tally { kept: 2, left: vec!["A".to_owned()], failed: Vec::new() };
      assert_eq!(tally.summary(true), "Server Pruner: kept 2, left 1, stopped early.\nLeft: A");
   }
}
