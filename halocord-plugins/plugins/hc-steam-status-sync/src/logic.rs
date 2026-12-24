//! Pure pieces of Steam Status Sync: which Steam status a Discord status
//! maps to, the link that sets it, and reading Discord's proto update.

/// The Steam statuses a Discord status can become, as Steam spells them.
/// "none" means leave Steam alone.
pub const STEAM: [&str; 5] = ["online", "away", "invisible", "offline", "none"];

/// The link that tells Steam to take `steam` as your chat status, or none
/// when Steam has no such status (or "none" asks for nothing).
#[must_use]
pub fn uri(steam: &str) -> Option<String> {
   let lower = steam.to_ascii_lowercase();
   ["online", "away", "invisible", "offline"]
      .contains(&lower.as_str())
      .then(|| format!("steam://friends/status/{lower}"))
}

/// The Steam status for Discord status `discord`, given the four settings in
/// `online, idle, dnd, invisible` order.
#[must_use]
pub fn mapped(discord: &str, settings: [&str; 4]) -> Option<&'static str> {
   let at = match discord {
      "online" => 0,
      "idle" => 1,
      "dnd" => 2,
      "invisible" => 3,
      _ => return None,
   };
   let steam = settings[at];
   STEAM.iter().find(|known| **known == steam).filter(|known| **known != "none").copied()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn mapping_follows_the_settings() {
      let settings = ["online", "away", "none", "invisible"];
      assert_eq!(mapped("online", settings), Some("online"));
      assert_eq!(mapped("idle", settings), Some("away"));
      assert_eq!(mapped("dnd", settings), None);
      assert_eq!(mapped("invisible", settings), Some("invisible"));
      assert_eq!(mapped("offline", settings), None);
   }

   #[test]
   fn only_real_steam_statuses_open() {
      assert_eq!(uri("away").as_deref(), Some("steam://friends/status/away"));
      assert_eq!(uri("none"), None);
      assert_eq!(uri("busy"), None);
      assert_eq!(uri("online/extra"), None);
      assert_eq!(uri(""), None);
   }
}
