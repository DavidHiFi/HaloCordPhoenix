//! Account age from a Discord id, with no Sunbird calls, so it tests on the host.

const DISCORD_EPOCH: u64 = 1_420_070_400_000;
pub const DAY: u64 = 86_400_000;

/// When the account with this id was made, in Unix milliseconds.
#[must_use]
pub const fn created_at(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// How old the account is at `now`, when it is younger than `days`.
#[must_use]
pub fn young(id: u64, now: u64, days: f64) -> Option<u64> {
   let age = now.checked_sub(created_at(id))?;
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "days clamped to ten years"
   )]
   let limit = (days.clamp(0.0, 3650.0) * DAY as f64) as u64;
   (age < limit).then_some(age)
}

/// The words for a profile, as the original's tooltip had them.
#[must_use]
pub fn created(age: u64) -> String {
   format!("Account created {} days ago", age / DAY)
}

/// `5h`, `3d` or `2w`, the largest whole unit.
#[must_use]
pub fn short_age(age: u64) -> String {
   let hours = age / 3_600_000;
   let days = age / DAY;
   if days >= 14 {
      format!("{}w", days / 7)
   } else if days >= 1 {
      format!("{days}d")
   } else if hours >= 1 {
      format!("{hours}h")
   } else {
      format!("{}m", age / 60_000)
   }
}

/// `#RGB`, `#RRGGBB` or `#AARRGGBB` as ARGB, opaque unless given alpha.
#[must_use]
pub fn color(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let value = u32::from_str_radix(hex, 16).ok()?;
   match hex.len() {
      3 => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         Some(0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
      },
      6 => Some(0xFF00_0000 | value),
      8 => Some(value),
      _ => None,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn snowflake_time() {
      // Discord's documented example id.
      assert_eq!(created_at(175_928_847_299_117_063), 1_462_015_105_796);
   }

   #[test]
   fn young_and_old() {
      let id = 175_928_847_299_117_063;
      let made = created_at(id);
      assert_eq!(young(id, made + 2 * DAY, 7.0), Some(2 * DAY));
      assert_eq!(young(id, made + 8 * DAY, 7.0), None);
      assert_eq!(young(id, made - 1, 7.0), None);
      assert_eq!(young(id, made + DAY, 0.0), None);
   }

   #[test]
   fn ages() {
      assert_eq!(created(3 * DAY + 5), "Account created 3 days ago");
      assert_eq!(short_age(5 * 60_000), "5m");
      assert_eq!(short_age(3 * 3_600_000), "3h");
      assert_eq!(short_age(3 * DAY), "3d");
      assert_eq!(short_age(21 * DAY), "3w");
   }

   #[test]
   fn colors() {
      assert_eq!(color("#57F287"), Some(0xFF57_F287));
      assert_eq!(color("fff"), Some(0xFFFF_FFFF));
      assert_eq!(color("#8057F287"), Some(0x8057_F287));
      assert_eq!(color("green"), None);
   }
}
