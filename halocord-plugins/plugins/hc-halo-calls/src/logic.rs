//! What a call tile asks Sunbird for, worked out from the settings and a person's profile.

/// How the host reads a tile's look.
pub const SPEC: &str = "sunbird:call-tile?";
/// Discord's speaking green, the glow when no colour of your own is set.
pub const SPEAKING: u32 = 0x23_A55A;
/// Tries at a person's profile before giving up for the session.
pub const TRIES: u32 = 4;
/// The wait between two profile look-ups, in milliseconds.
pub const GAP_MS: u32 = 300;

/// One tile's look.
pub struct Look<'a> {
   /// Corner rounding of the tile, in pixels.
   pub corner:  f64,
   /// Rounding of the picture, in percent of its side.
   pub radius:  f64,
   /// The picture's size, in percent of the tile.
   pub zoom:    f64,
   /// One of the nine spots, like `center` or `top-left`.
   pub at:      &'a str,
   pub hide:    bool,
   /// The glow lights the picture instead of the tile's border.
   pub picture: bool,
   pub colors:  (u32, u32),
   pub hover:   bool,
   pub avatar:  Option<&'a str>,
   pub banner:  Option<&'a str>,
   /// When an animated banner moves: `hover`, `always` or `never`.
   pub play:    &'a str,
}

/// The text the host reads as `look`.
pub fn spec(look: &Look) -> String {
   let mut text = format!(
      "{SPEC}corner={}&radius={}&zoom={}&at={}&ring={}&c1={:06X}&c2={:06X}",
      look.corner.clamp(0.0, 100.0).round(),
      // 50 and up is a circle.
      look.radius.clamp(0.0, 50.0).round(),
      look.zoom.clamp(10.0, 100.0).round(),
      look.at,
      if look.picture { "picture" } else { "box" },
      look.colors.0,
      look.colors.1,
   );
   if look.hide {
      text.push_str("&hide=1");
   }
   if look.hover {
      text.push_str("&hover=1");
   }
   for (key, path) in [("avatar", look.avatar), ("banner", look.banner)] {
      if let Some(path) = path {
         text.push_str(&format!("&{key}={path}"));
      }
   }
   if look.banner.is_some() && look.play != "hover" {
      text.push_str(&format!("&play={}", look.play));
   }
   text
}

/// `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` as `0xRRGGBB`, the alpha dropped.
pub fn hex(text: &str) -> Option<u32> {
   let digits = text.trim().strip_prefix('#')?;
   if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
      return None;
   }
   let full: String = match digits.len() {
      3 | 4 => digits[..3].chars().flat_map(|c| [c, c]).collect(),
      6 | 8 => digits[..6].to_owned(),
      _ => return None,
   };
   u32::from_str_radix(&full, 16).ok()
}

/// The glow's two colours: your own first colour when the override is on, else Discord's
/// green, and the second colour when it is a colour, else the first again.
pub fn glow(custom: bool, first: &str, second: &str) -> (u32, u32) {
   let one = if custom { hex(first) } else { None }.unwrap_or(SPEAKING);
   (one, hex(second).unwrap_or(one))
}

/// What a person's profile gives a tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pictures {
   pub avatar: Option<String>,
   pub banner: Option<String>,
}

/// A hash safe to put in a path, like `a_1b2c`.
fn hash(text: Option<&str>) -> Option<&str> {
   text.filter(|hash| {
      !hash.is_empty()
         && hash.len() <= 64
         && hash.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
   })
}

/// The picture path of `user`: their server picture in `guild`, else their own, else
/// Discord's default for them.
pub fn avatar(
   user: u64,
   guild: Option<u64>,
   member: Option<&str>,
   own: Option<&str>,
   discriminator: Option<&str>,
) -> String {
   if let (Some(guild), Some(member)) = (guild, hash(member)) {
      return format!("guilds/{guild}/users/{user}/avatars/{member}");
   }
   if let Some(own) = hash(own) {
      return format!("avatars/{user}/{own}");
   }
   // Old tags pick by their number, new names by the account's age.
   let index = match discriminator.and_then(|tag| tag.parse::<u64>().ok()) {
      Some(tag) if tag > 0 => tag % 5,
      _ => (user >> 22) % 6,
   };
   format!("embed/avatars/{index}")
}

/// The banner path of `user`, if they set one.
pub fn banner(user: u64, banner: Option<&str>) -> Option<String> {
   hash(banner).map(|banner| format!("banners/{user}/{banner}"))
}

/// The profile route for `user`, seen from `guild`.
pub fn route(user: u64, guild: Option<u64>) -> String {
   match guild {
      Some(guild) => format!("/users/{user}/profile?with_mutual_guilds=false&guild_id={guild}"),
      None => format!("/users/{user}/profile?with_mutual_guilds=false"),
   }
}

/// How long to wait before trying a failed look-up again, after `tries` tries.
pub const fn retry_ms(tries: u32) -> u32 {
   5000 * tries
}

#[cfg(test)]
mod tests {
   use super::*;

   fn look() -> Look<'static> {
      Look {
         corner:  16.0,
         radius:  12.0,
         zoom:    90.0,
         at:      "center",
         hide:    false,
         picture: true,
         colors:  (0x89_B4FA, 0xCB_A6F7),
         hover:   true,
         avatar:  Some("avatars/1/a_b"),
         banner:  Some("banners/1/c"),
         play:    "hover",
      }
   }

   #[test]
   fn his_tiles_read_back() {
      assert_eq!(
         spec(&look()),
         "sunbird:call-tile?corner=16&radius=12&zoom=90&at=center&ring=picture&c1=89B4FA\
          &c2=CBA6F7&hover=1&avatar=avatars/1/a_b&banner=banners/1/c"
      );
   }

   #[test]
   fn the_defaults_leave_out_what_is_off() {
      let plain = Look {
         corner: 12.0,
         radius: 5.0,
         zoom: 100.0,
         picture: false,
         colors: (SPEAKING, SPEAKING),
         hover: false,
         avatar: None,
         banner: None,
         ..look()
      };
      assert_eq!(
         spec(&plain),
         "sunbird:call-tile?corner=12&radius=5&zoom=100&at=center&ring=box&c1=23A55A&c2=23A55A"
      );
   }

   #[test]
   fn a_banner_says_when_it_moves() {
      let always = Look { play: "always", ..look() };
      assert!(spec(&always).ends_with("&banner=banners/1/c&play=always"));
      let bare = Look { banner: None, ..always };
      assert!(!spec(&bare).contains("play"));
   }

   #[test]
   fn a_round_picture_stops_at_a_circle() {
      let round = Look { radius: 52.0, ..look() };
      assert!(spec(&round).contains("&radius=50&"));
   }

   #[test]
   fn colours_take_every_hex_form() {
      assert_eq!(hex("#89B4FA"), Some(0x89_B4FA));
      assert_eq!(hex(" #abc "), Some(0xAA_BBCC));
      assert_eq!(hex("#abcd"), Some(0xAA_BBCC));
      assert_eq!(hex("#89b4fa80"), Some(0x89_B4FA));
      assert_eq!(hex("89B4FA"), None);
      assert_eq!(hex("#12345"), None);
      assert_eq!(hex("#ggg"), None);
      assert_eq!(hex(""), None);
   }

   #[test]
   fn the_glow_follows_the_original() {
      assert_eq!(glow(false, "#89B4FA", ""), (SPEAKING, SPEAKING));
      assert_eq!(glow(true, "#89B4FA", ""), (0x89_B4FA, 0x89_B4FA));
      assert_eq!(glow(true, "#89B4FA", "#CBA6F7"), (0x89_B4FA, 0xCB_A6F7));
      // The second colour counts with the override off too.
      assert_eq!(glow(false, "#89B4FA", "#CBA6F7"), (SPEAKING, 0xCB_A6F7));
      assert_eq!(glow(true, "nope", "nope"), (SPEAKING, SPEAKING));
   }

   #[test]
   fn the_picture_falls_back_in_order() {
      assert_eq!(
         avatar(7, Some(9), Some("m1"), Some("a1"), Some("0")),
         "guilds/9/users/7/avatars/m1"
      );
      assert_eq!(avatar(7, None, Some("m1"), Some("a_1"), None), "avatars/7/a_1");
      assert_eq!(avatar(7, Some(9), None, Some("a1"), None), "avatars/7/a1");
      assert_eq!(avatar(7, Some(9), Some("../x"), None, Some("1234")), "embed/avatars/4");
      let id = 80_351_110_224_678_912_u64;
      let picked = format!("embed/avatars/{}", (id >> 22) % 6);
      assert_eq!(avatar(id, None, None, None, Some("0")), picked);
   }

   #[test]
   fn banners_need_a_clean_hash() {
      assert_eq!(banner(7, Some("a_b2")).as_deref(), Some("banners/7/a_b2"));
      assert_eq!(banner(7, Some("")), None);
      assert_eq!(banner(7, Some("x/y")), None);
      assert_eq!(banner(7, None), None);
   }

   #[test]
   fn the_route_asks_for_the_server_picture() {
      assert_eq!(route(7, Some(9)), "/users/7/profile?with_mutual_guilds=false&guild_id=9");
      assert_eq!(route(7, None), "/users/7/profile?with_mutual_guilds=false");
   }

   #[test]
   fn retries_wait_longer_each_time() {
      assert_eq!(retry_ms(1), 5000);
      assert_eq!(retry_ms(3), 15000);
   }
}
