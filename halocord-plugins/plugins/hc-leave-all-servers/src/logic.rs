//! Which servers the list shows, what a leave reply means and the words around them, with no
//! Sunbird calls, so it tests on the host.

/// One server from `/users/@me/guilds`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
   pub id:    u64,
   pub name:  String,
   pub owner: bool,
}

impl Server {
   /// The row text, which marks a server the account owns.
   #[must_use]
   pub fn label(&self) -> String {
      if self.owner { format!("{} (owner)", self.name) } else { self.name.clone() }
   }
}

/// Sorts servers by name, ignoring case, then by id so the order is stable.
pub fn sort(servers: &mut [Server]) {
   servers.sort_by(|a, b| {
      a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id))
   });
}

/// The indexes of `servers` whose name holds `query`, ignoring case. An empty query shows all.
#[must_use]
pub fn shown(servers: &[Server], query: &str) -> Vec<usize> {
   let query = query.trim().to_lowercase();
   servers
      .iter()
      .enumerate()
      .filter(|(_, server)| query.is_empty() || server.name.to_lowercase().contains(&query))
      .map(|(at, _)| at)
      .collect()
}

/// Whether every shown server is ticked. False when none is shown.
#[must_use]
pub fn all_ticked(shown: &[usize], ticked: &[bool]) -> bool {
   !shown.is_empty() && shown.iter().all(|&at| ticked.get(at).copied().unwrap_or(false))
}

/// What one leave reply means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
   Left,
   /// Rate limited: wait this many milliseconds and try again.
   Wait(u32),
   Failed,
}

/// Reads a leave reply. `retry_after` is Discord's seconds to wait on a 429. A 404 means
/// the server was already left.
#[must_use]
pub fn outcome(status: u16, retry_after: Option<f64>) -> Outcome {
   match status {
      200..=299 | 404 => Outcome::Left,
      429 => Outcome::Wait(wait_ms(retry_after.unwrap_or(1.0))),
      _ => Outcome::Failed,
   }
}

/// Discord's `retry_after` seconds as milliseconds, plus a little slack, capped at a minute.
#[must_use]
pub fn wait_ms(seconds: f64) -> u32 {
   let ms = (seconds.max(0.0) * 1000.0 + 100.0).min(60_000.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
   let ms = ms as u32;
   ms
}

/// `count` with `word`, plural when it is not one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

/// The line over the list.
#[must_use]
pub fn summary(ticked: usize, safe: bool) -> String {
   let mode = if safe { " · Safe mode active (owners excluded)" } else { "" };
   format!("{} selected{mode}", plural(ticked, "server"))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn server(id: u64, name: &str) -> Server {
      Server {
         id,
         name: name.to_owned(),
         owner: false,
      }
   }

   #[test]
   fn search_matches_the_name() {
      let servers = [server(1, "Ana B"), server(2, "Zed"), server(3, "Bobby")];
      assert_eq!(shown(&servers, ""), [0, 1, 2]);
      assert_eq!(shown(&servers, " BO "), [2]);
      assert!(shown(&servers, "q").is_empty());
   }

   #[test]
   fn sorts_by_name() {
      let mut servers = vec![server(2, "zed"), server(1, "Ana"), server(3, "ana")];
      sort(&mut servers);
      let ids: Vec<u64> = servers.iter().map(|server| server.id).collect();
      assert_eq!(ids, [1, 3, 2]);
   }

   #[test]
   fn all_ticked_needs_one_shown() {
      assert!(!all_ticked(&[], &[true]));
      assert!(all_ticked(&[0, 2], &[true, false, true]));
      assert!(!all_ticked(&[0, 1], &[true, false]));
   }

   #[test]
   fn reads_replies() {
      assert_eq!(outcome(204, None), Outcome::Left);
      assert_eq!(outcome(404, None), Outcome::Left);
      assert_eq!(outcome(429, Some(2.5)), Outcome::Wait(2600));
      assert_eq!(outcome(429, Some(500.0)), Outcome::Wait(60_000));
      assert_eq!(outcome(400, None), Outcome::Failed);
   }

   #[test]
   fn words() {
      assert_eq!(summary(1, false), "1 server selected");
      assert_eq!(summary(5, true), "5 servers selected · Safe mode active (owners excluded)");
      assert!(Server { owner: true, ..server(1, "Mine") }.label().ends_with("(owner)"));
   }
}
