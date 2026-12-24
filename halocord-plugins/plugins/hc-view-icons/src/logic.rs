//! Links to people's and servers' pictures on Discord's picture host.

const CDN: &str = "https://cdn.discordapp.com";

/// The size the original picture opens at.
pub const ORIGINAL: &str = "4096";

/// The picture a menu row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
   Avatar { user: u64, hash: Option<String> },
   ServerAvatar { guild: u64, user: u64, hash: String },
   Decoration(String),
   Icon { guild: u64, hash: String },
   Banner { guild: u64, hash: String },
}

/// The picture's link: `format` for a still one, webp for a moving one.
#[must_use]
pub fn link(picture: &Picture, format: &str, size: &str) -> String {
   let path = match picture {
      Picture::Avatar { user, hash: Some(hash) } => format!("avatars/{user}/{hash}"),
      Picture::Avatar { user, hash: None } => return format!("{CDN}/embed/avatars/{}.png", (user >> 22) % 6),
      Picture::ServerAvatar { guild, user, hash } => format!("guilds/{guild}/users/{user}/avatars/{hash}"),
      // Decorations are only served as png, moving when passed through as they are.
      Picture::Decoration(asset) => return format!("{CDN}/avatar-decoration-presets/{asset}.png?size={size}&passthrough=true"),
      Picture::Icon { guild, hash } => format!("icons/{guild}/{hash}"),
      Picture::Banner { guild, hash } => format!("banners/{guild}/{hash}"),
   };
   let moving = path.rsplit('/').next().is_some_and(|hash| hash.starts_with("a_"));
   if moving {
      format!("{CDN}/{path}.webp?size={size}&animated=true")
   } else {
      format!("{CDN}/{path}.{format}?size={size}")
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn still_pictures_use_the_picked_format() {
      let avatar = Picture::Avatar { user: 7, hash: Some("abc".to_owned()) };
      assert_eq!(link(&avatar, "png", "1024"), "https://cdn.discordapp.com/avatars/7/abc.png?size=1024");
      let icon = Picture::Icon { guild: 9, hash: "def".to_owned() };
      assert_eq!(link(&icon, "jpg", ORIGINAL), "https://cdn.discordapp.com/icons/9/def.jpg?size=4096");
   }

   #[test]
   fn moving_pictures_are_always_webp() {
      let avatar = Picture::ServerAvatar { guild: 1, user: 2, hash: "a_x".to_owned() };
      assert_eq!(link(&avatar, "png", "512"), "https://cdn.discordapp.com/guilds/1/users/2/avatars/a_x.webp?size=512&animated=true");
      let banner = Picture::Banner { guild: 1, hash: "a_y".to_owned() };
      assert_eq!(link(&banner, "jpg", "512"), "https://cdn.discordapp.com/banners/1/a_y.webp?size=512&animated=true");
   }

   #[test]
   fn people_without_an_avatar_get_the_default_one() {
      let avatar = Picture::Avatar { user: 3 << 22, hash: None };
      assert_eq!(link(&avatar, "webp", "1024"), "https://cdn.discordapp.com/embed/avatars/3.png");
   }

   #[test]
   fn decorations_stay_png() {
      let decoration = Picture::Decoration("a_z".to_owned());
      assert!(link(&decoration, "webp", "128").ends_with("/a_z.png?size=128&passthrough=true"));
   }
}
