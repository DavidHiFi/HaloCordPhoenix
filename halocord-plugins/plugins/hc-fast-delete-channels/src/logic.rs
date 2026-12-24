//! The request and the wording behind a one-click channel delete.

/// Where deleting `channel` goes. Threads are channels too, so one route covers both.
pub fn route(channel: u64) -> String {
   format!("/channels/{channel}")
}

/// Why Discord said no, in words.
pub fn refusal(status: u16) -> String {
   match status {
      401 | 403 => "you need the Manage Channels permission".to_owned(),
      404 => "that channel is already gone".to_owned(),
      429 => "Discord asked to slow down, try again in a moment".to_owned(),
      0 => "no answer from Discord".to_owned(),
      other => format!("Discord answered {other}"),
   }
}

/// The question asked before deleting, when asking is on.
pub fn question(name: Option<&str>) -> String {
   match name.map(str::trim).filter(|name| !name.is_empty()) {
      Some(name) => format!("Delete #{name}? This cannot be undone."),
      None => "Delete this channel? This cannot be undone.".to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_the_route() {
      assert_eq!(route(123), "/channels/123");
   }

   #[test]
   fn explains_refusals() {
      assert_eq!(refusal(403), "you need the Manage Channels permission");
      assert_eq!(refusal(404), "that channel is already gone");
      assert_eq!(refusal(502), "Discord answered 502");
   }

   #[test]
   fn asks_by_name() {
      assert_eq!(question(Some("general")), "Delete #general? This cannot be undone.");
      assert_eq!(question(Some("  ")), "Delete this channel? This cannot be undone.");
      assert_eq!(question(None), "Delete this channel? This cannot be undone.");
   }
}
