//! Links to a person's avatar and banner on Discord's picture host.

const CDN: &str = "https://cdn.discordapp.com";

/// The still-picture file type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Still {
   Png,
   Webp,
   Jpg,
}

impl Still {
   #[must_use]
   pub const fn ext(self) -> &'static str {
      match self {
         Self::Png => "png",
         Self::Webp => "webp",
         Self::Jpg => "jpg",
      }
   }
}

/// How a link is built.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
   pub size:     u32,
   pub still:    Still,
   pub animated: bool,
}

/// The nearest size Discord serves: a power of two from 16 to 4096.
#[must_use]
pub fn snap_size(wanted: f64) -> u32 {
   let wanted = if wanted.is_finite() { wanted.clamp(16.0, 4096.0) } else { 4096.0 };
   let mut size = 16_u32;
   while size < 4096 && f64::from(size * 2) <= wanted * 1.414 {
      size *= 2;
   }
   size
}

fn file(hash: &str, shape: Shape) -> String {
   let ext = if shape.animated && hash.starts_with("a_") { "gif" } else { shape.still.ext() };
   format!("{hash}.{ext}?size={}", shape.size)
}

/// A person's own avatar, or Discord's default one when they have none.
#[must_use]
pub fn avatar(user: u64, hash: Option<&str>, shape: Shape) -> String {
   match hash.filter(|hash| !hash.is_empty()) {
      Some(hash) => format!("{CDN}/avatars/{user}/{}", file(hash, shape)),
      None => format!("{CDN}/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

/// A person's avatar for one server.
#[must_use]
pub fn server_avatar(guild: u64, user: u64, hash: &str, shape: Shape) -> String {
   format!("{CDN}/guilds/{guild}/users/{user}/avatars/{}", file(hash, shape))
}

/// A person's banner.
#[must_use]
pub fn banner(user: u64, hash: &str, shape: Shape) -> String {
   format!("{CDN}/banners/{user}/{}", file(hash, shape))
}

/// A person's banner for one server.
#[must_use]
pub fn server_banner(guild: u64, user: u64, hash: &str, shape: Shape) -> String {
   format!("{CDN}/guilds/{guild}/users/{user}/banners/{}", file(hash, shape))
}

#[cfg(test)]
mod tests {
   use super::*;

   const SHAPE: Shape = Shape {
      size:     4096,
      still:    Still::Png,
      animated: true,
   };

   #[test]
   fn sizes_snap_to_powers_of_two() {
      assert_eq!(snap_size(4096.0), 4096);
      assert_eq!(snap_size(9000.0), 4096);
      assert_eq!(snap_size(1000.0), 1024);
      assert_eq!(snap_size(600.0), 512);
      assert_eq!(snap_size(1.0), 16);
      assert_eq!(snap_size(f64::NAN), 4096);
   }

   #[test]
   fn avatars() {
      assert_eq!(avatar(1, Some("abc"), SHAPE), "https://cdn.discordapp.com/avatars/1/abc.png?size=4096");
      assert_eq!(avatar(1, Some("a_abc"), SHAPE), "https://cdn.discordapp.com/avatars/1/a_abc.gif?size=4096");
      let still = Shape {
         animated: false,
         still: Still::Webp,
         ..SHAPE
      };
      assert_eq!(avatar(1, Some("a_abc"), still), "https://cdn.discordapp.com/avatars/1/a_abc.webp?size=4096");
      assert_eq!(avatar(5 << 22, None, SHAPE), "https://cdn.discordapp.com/embed/avatars/5.png");
      assert_eq!(avatar(6 << 22, Some(""), SHAPE), "https://cdn.discordapp.com/embed/avatars/0.png");
   }

   #[test]
   fn banners_and_server_pictures() {
      assert_eq!(banner(2, "b", SHAPE), "https://cdn.discordapp.com/banners/2/b.png?size=4096");
      assert_eq!(
         server_avatar(9, 2, "a_c", SHAPE),
         "https://cdn.discordapp.com/guilds/9/users/2/avatars/a_c.gif?size=4096"
      );
      assert_eq!(server_banner(9, 2, "d", SHAPE), "https://cdn.discordapp.com/guilds/9/users/2/banners/d.png?size=4096");
   }
}
