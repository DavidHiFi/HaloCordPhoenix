//! Custom Profile's plain logic: the original's badge list, the Nitro and boost dates it makes up,
//! colours, and the order badges go in.

/// A year, month and day.
pub type Date = (i64, u32, u32);

/// The original's flag badges, in the order it shows them, as (name, picture). Discord's own
/// picture names, so no address is needed.
pub const STAFF: Flag = Flag { name: "Discord Staff", icon: "5e74e9b61934fc1f67c65515d1f7e60d" };
pub const PARTNER: Flag = Flag { name: "Partnered Server Owner", icon: "3f9748e53446a137a052f3454e2de41e" };
pub const EVENTS: Flag = Flag { name: "HypeSquad Events", icon: "bf01d1073931f921909045f3a39fd264" };
pub const HUNTER_GOLD: Flag = Flag { name: "Discord Bug Hunter Level 2", icon: "848f79194d4be5ff5f81505cbd0ce1e6" };
pub const BALANCE: Flag = Flag { name: "HypeSquad Balance", icon: "3aa41de486fa12454c3761e8e223442e" };
pub const BRAVERY: Flag = Flag { name: "HypeSquad Bravery", icon: "8a88d63823d8a71cd5e390baa45efa02" };
pub const BRILLIANCE: Flag = Flag { name: "HypeSquad Brilliance", icon: "011940fd013da3f7fb926e4a1cd2e618" };
pub const HUNTER: Flag = Flag { name: "Discord Bug Hunter", icon: "2717692c7dca7289b35297368a940dd0" };
pub const BOT_DEVELOPER: Flag = Flag { name: "Early Verified Bot Developer", icon: "6df5892e0f35b051f8b61eace34f4967" };
pub const MODERATOR: Flag = Flag { name: "Moderator Programmes Alumni", icon: "fee1624003e2fee35cb398e125dc479b" };
pub const EARLY: Flag = Flag { name: "Early Supporter", icon: "7060786766c9c840eb3019e725d2b358" };
pub const DEVELOPER: Flag = Flag { name: "Active Developer", icon: "6bdc42827a38498929a4920da12695d9" };
pub const OLD_NAME: &str = "6de6d34650760ba5551a79732e98ed60";
pub const QUEST: Flag = Flag { name: "Completed a Quest", icon: "7d9ae358c8c5e118768335dbe68b4fb8" };
pub const ORBS: Flag = Flag { name: "Orbs: Apprentice", icon: "83d8a1eb09a8d64e59233eec5d4d5c2d" };

#[derive(Clone, Copy)]
pub struct Flag {
   pub name: &'static str,
   pub icon: &'static str,
}

/// The Nitro badges: months, name, picture.
pub const NITRO: [(u32, &str, &str); 9] = [
   (0, "Nitro", "2ba85e8026a8614b640c2837bcdfe21b"),
   (1, "Nitro Bronze", "4f33c4a9c64ce221936bd256c356f91f"),
   (2, "Nitro Silver", "4514fab914bdbfb4ad2fa23df76121a6"),
   (3, "Nitro Gold", "2895086c18d5531d499862e41d1155a6"),
   (6, "Nitro Platinum", "0334688279c8359120922938dcb1d6f8"),
   (12, "Nitro Diamond", "0d61871f72bb9a33a7ae568c1fb4f20a"),
   (24, "Nitro Emerald", "11e2d339068b55d3a506cff34d3780f3"),
   (36, "Nitro Ruby", "cd5e2cfd9d7f27a8cdcd3e8a8d5dc9f4"),
   (72, "Nitro Opal", "5b154df19c53dce2af92c9b61e6be5e2"),
];

/// The boost badges: months, picture.
pub const BOOST: [(u32, &str); 9] = [
   (1, "51040c70d4f20a921ad6674ff86fc95c"),
   (2, "0e4080d1d333bc7ad29ef6528b6f2fb7"),
   (3, "72bed924410c304dbe3d00a6e593ff59"),
   (6, "df199d2050d3ed4ebf84d64ae83989f8"),
   (9, "996b3e870e8a22ce519b3a50e6bdd52f"),
   (12, "991c9f39ee33d7537d9f408c3e53141e"),
   (15, "cb3ae83c15e970e8f3d410bc62cb8b99"),
   (18, "7142225d31238f6387d9f09efaa02759"),
   (24, "ec92202290b48d0879b7413d2dde3bab"),
];

const fn days_in(year: i64, month: u32) -> u32 {
   match month {
      2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
      2 => 28,
      4 | 6 | 9 | 11 => 30,
      _ => 31,
   }
}

/// The made-up start date of a badge `months` old, as the original picks it: that many months back,
/// on a day that is always the same for one account.
#[must_use]
pub fn since(user: u64, salt: u32, months: u32, (year, month, day): Date) -> Date {
   let hash = user.to_string().bytes().fold(0_i32, |hash, byte| hash.wrapping_mul(31).wrapping_add(i32::from(byte)));
   let seed = hash.unsigned_abs().wrapping_add(salt);
   let index = year * 12 + i64::from(month) - 1 - i64::from(months);
   let (year, month) = (index.div_euclid(12), u32::try_from(index.rem_euclid(12)).unwrap_or(0) + 1);
   let picked = seed % days_in(year, month) + 1;
   // A badge from this month can't start later than today.
   (year, month, if months == 0 { picked.min(day) } else { picked })
}

/// A date as the original's badges write it, like 6/24/25.
#[must_use]
pub fn short((year, month, day): Date) -> String {
   format!("{month}/{day}/{:02}", year.rem_euclid(100))
}

/// A date as Discord's profile carries it.
#[must_use]
pub fn iso((year, month, day): Date) -> String {
   format!("{year:04}-{month:02}-{day:02}T12:00:00+00:00")
}

/// A colour typed as `#89b4fa`, `89b4fa` or `#8bf`, as Discord's number.
#[must_use]
pub fn colour(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
      return None;
   }
   match hex.len() {
      6 => u32::from_str_radix(hex, 16).ok(),
      3 => u32::from_str_radix(&hex.chars().flat_map(|ch| [ch, ch]).collect::<String>(), 16).ok(),
      _ => None,
   }
}

/// The profile's two colours. One typed colour is used for both; a broken one counts as empty.
#[must_use]
pub fn theme(first: &str, second: &str) -> Option<(u32, u32)> {
   match (colour(first), colour(second)) {
      (Some(first), Some(second)) => Some((first, second)),
      (Some(only), None) | (None, Some(only)) => Some((only, only)),
      (None, None) => None,
   }
}

/// A web picture as a picture name Sunbird turns back into its address, none unless it is https.
#[must_use]
pub fn picture(url: &str) -> Option<String> {
   let url = url.trim();
   (url.len() > "https://".len() && url.starts_with("https://")).then(|| {
      let mut name = String::from("phx_u_");
      for byte in url.bytes() {
         name.push_str(&format!("{byte:02x}"));
      }
      name
   })
}

/// Whether one of the account's own badges gives way: its Nitro or boost badge when that kind is
/// changed here, or one with the same picture as a badge being added.
#[must_use]
pub fn replaced(id: &str, icon: &str, nitro: bool, boost: bool, added: &[String]) -> bool {
   (nitro && id.starts_with("premium"))
      || (boost && id.starts_with("guild_booster"))
      || (!icon.is_empty() && added.iter().any(|badge| badge.contains(icon)))
}

/// Whether `path` asks for the account `me`'s own profile.
#[must_use]
pub fn is_mine(path: &str, me: u64) -> bool {
   let path = path.split(['?', '#']).next().unwrap_or(path);
   path
      .strip_prefix("/users/")
      .and_then(|rest| rest.strip_suffix("/profile"))
      .is_some_and(|id| id == "@me" || id.parse() == Ok(me))
}

#[cfg(test)]
mod tests {
   use super::*;

   const TODAY: Date = (2026, 12, 18);

   #[test]
   fn only_the_own_profile_is_touched() {
      assert!(is_mine("/users/42/profile", 42));
      assert!(is_mine("/users/42/profile?with_mutual_guilds=true", 42));
      assert!(is_mine("/users/@me/profile", 42));
      assert!(!is_mine("/users/43/profile", 42));
      assert!(!is_mine("/users/42/profile/effects", 42));
      assert!(!is_mine("/users/42", 42));
   }

   #[test]
   fn dates_go_back_the_right_months_and_stay_put() {
      let (year, month, day) = since(42, 0, 12, TODAY);
      assert_eq!((year, month), (2025, 12));
      assert!((1..=31).contains(&day));
      assert_eq!(since(42, 0, 12, TODAY), since(42, 0, 12, (2026, 12, 19)));
      let (year, month, _) = since(42, 7, 13, TODAY);
      assert_eq!((year, month), (2025, 11));
      for user in 0..200 {
         assert!(since(user, 7, 0, TODAY).2 <= 18, "never later than today");
         assert!(since(user, 7, 10, TODAY).2 <= 28, "February stays in February");
      }
   }

   #[test]
   fn dates_read_like_the_original() {
      assert_eq!(short((2025, 6, 4)), "6/4/25");
      assert_eq!(short((2008, 12, 24)), "12/24/08");
      assert_eq!(iso((2025, 6, 4)), "2025-06-04T12:00:00+00:00");
   }

   #[test]
   fn colours_are_read_kindly() {
      assert_eq!(colour("#89b4fa"), Some(0x89_B4_FA));
      assert_eq!(colour(" 89B4FA "), Some(0x89_B4_FA));
      assert_eq!(colour("#8bf"), Some(0x88_BB_FF));
      assert_eq!(colour(""), None);
      assert_eq!(colour("blue"), None);
      assert_eq!(colour("\u{e9}\u{e9}\u{e9}"), None);
      assert_eq!(theme("#000000", ""), Some((0, 0)));
      assert_eq!(theme("", "#8bf"), Some((0x88_BB_FF, 0x88_BB_FF)));
      assert_eq!(theme("nope", ""), None);
   }

   #[test]
   fn only_https_pictures_count() {
      assert_eq!(picture("https://a").as_deref(), Some("phx_u_68747470733a2f2f61"));
      assert_eq!(picture("http://a.example/b.png"), None);
      assert_eq!(picture("https://"), None);
      assert_eq!(picture(""), None);
   }

   #[test]
   fn real_badges_give_way_only_when_changed() {
      let added = [format!("{{\"icon\":\"{}\"}}", STAFF.icon)];
      assert!(replaced("premium_tenure_12_month_v2", "x", true, false, &[]));
      assert!(!replaced("premium_tenure_12_month_v2", "x", false, true, &[]));
      assert!(replaced("guild_booster_lvl3", "x", false, true, &[]));
      assert!(replaced("staff", STAFF.icon, false, false, &added));
      assert!(!replaced("quest_completed", QUEST.icon, true, true, &added));
      assert!(!replaced("odd", "", false, false, &added));
   }

   #[test]
   fn months_have_their_days() {
      assert_eq!((days_in(2028, 2), days_in(2026, 2), days_in(2100, 2)), (29, 28, 28));
      assert_eq!((days_in(2026, 4), days_in(2026, 12)), (30, 31));
   }
}
