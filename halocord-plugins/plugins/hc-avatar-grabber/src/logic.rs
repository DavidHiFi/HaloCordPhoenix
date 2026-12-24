//! Builds avatar links, with no Sunbird calls, so it tests on the host.

/// Picture sizes Discord's image server hands out.
const SIZES: [u32; 9] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];

/// The allowed size nearest to `wanted`.
#[must_use]
pub fn size(wanted: f64) -> u32 {
   SIZES
      .into_iter()
      .min_by(|a, b| (f64::from(*a) - wanted).abs().total_cmp(&(f64::from(*b) - wanted).abs()))
      .unwrap_or(1024)
}

/// The link to `user`'s avatar, or to Discord's stand-in picture when they have none.
/// Moving avatars (hash starting `a_`) stay moving when `animated` is on.
#[must_use]
pub fn avatar(user: u64, hash: Option<&str>, animated: bool, size: u32) -> String {
   match hash.filter(|hash| !hash.is_empty()) {
      Some(hash) => {
         let kind = if animated && hash.starts_with("a_") { "gif" } else { "png" };
         format!("https://cdn.discordapp.com/avatars/{user}/{hash}.{kind}?size={size}")
      },
      None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sizes_snap_to_allowed() {
      assert_eq!(size(1000.0), 1024);
      assert_eq!(size(1.0), 16);
      assert_eq!(size(99_999.0), 4096);
   }

   #[test]
   fn avatar_links() {
      assert_eq!(
         avatar(1, Some("a_ff"), true, 1024),
         "https://cdn.discordapp.com/avatars/1/a_ff.gif?size=1024"
      );
      assert_eq!(avatar(1, Some("a_ff"), false, 64), "https://cdn.discordapp.com/avatars/1/a_ff.png?size=64");
      assert_eq!(avatar(5 << 22, None, true, 64), "https://cdn.discordapp.com/embed/avatars/5.png");
      assert_eq!(avatar(6 << 22, Some(""), true, 64), "https://cdn.discordapp.com/embed/avatars/0.png");
   }
}
