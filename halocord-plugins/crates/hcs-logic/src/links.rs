//! Links to people on Discord, so every plugin shows the same picture and opens the same profile.

/// The link to a person's picture, or to the default one Discord gives them without `hash`.
#[must_use]
pub fn avatar(user: u64, hash: Option<&str>, size: u32) -> String {
   match hash.filter(|hash| !hash.is_empty()) {
      Some(hash) => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size={size}"),
      None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

/// The link that opens a person's profile inside Discord.
#[must_use]
pub fn profile(user: u64) -> String {
   format!("discord://-/users/{user}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn links() {
      let own = avatar(1, Some("a_ff"), 64);
      assert_eq!(own, "https://cdn.discordapp.com/avatars/1/a_ff.png?size=64");
      assert_eq!(avatar(5 << 22, None, 64), "https://cdn.discordapp.com/embed/avatars/5.png");
      assert_eq!(avatar(6 << 22, Some(""), 64), "https://cdn.discordapp.com/embed/avatars/0.png");
      assert_eq!(profile(123), "discord://-/users/123");
   }
}
