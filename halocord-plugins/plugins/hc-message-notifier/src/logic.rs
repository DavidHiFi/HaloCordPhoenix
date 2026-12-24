//! Message Notifier's user list and place name. Std only, so it tests on the host.

/// The ids in a comma separated list, skipping anything that is not a number.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

/// `server#channel` in a server, the group's name in a named group DM, else "their dms".
#[must_use]
pub fn location(guild: Option<&str>, channel: Option<&str>) -> String {
   match (guild, channel) {
      (Some(guild), Some(channel)) => format!("{guild}#{channel}"),
      (Some(guild), None) => guild.to_owned(),
      (None, Some(channel)) => channel.to_owned(),
      (None, None) => "their dms".to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_list() {
      assert_eq!(ids(" 12, 34 ,x,,56"), vec![12, 34, 56]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn names_the_place() {
      assert_eq!(location(Some("Halo"), Some("general")), "Halo#general");
      assert_eq!(location(None, Some("Squad")), "Squad");
      assert_eq!(location(None, None), "their dms");
   }
}
