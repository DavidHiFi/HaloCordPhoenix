//! Glass for menus: how see-through the pop-out colour is, and the floating
//! tokens Discord paints menus, pop-ups and cards with.
//!
//! Menus draw inside Discord's own window, over its chat and lists, where
//! Windows cannot blur what is behind them. Sunbird lays every see-through
//! floating colour on a solid Mocha backing (`menu_backing` in its window
//! settings, at least 80 percent solid), so setting the glass amount here
//! changes how much of the menu colour shows over that backing, never
//! whether words behind the menu read through it.

/// The least glass opacity a menu keeps, matching Sunbird's window floor.
pub const MIN_GLASS_OPACITY: u32 = 80;

/// The most glass opacity a menu keeps: the colour exactly as typed.
pub const MAX_GLASS_OPACITY: u32 = 100;

/// Mocha base, the fallback when a colour box holds nothing readable.
const FALLBACK_RGB: (u8, u8, u8) = (0x1e, 0x1e, 0x2e);

/// Floating tokens Sunbird treats as menus and pop-ups but the token map in
/// `hcs-logic` does not name, because this Discord build's list lacks them.
/// They take the pop-out colour so a build that has them is not left light.
pub const EXTRA_FLOATING: &[&str] = &["background-floating", "bg-surface-overlay", "card-primary-bg"];

/// `#rgb`, `#rrggbb` or `#rrggbbaa` as red, green, blue, else `None`.
fn rgb_of(colour: &str) -> Option<(u8, u8, u8)> {
   let digits = colour.trim().strip_prefix('#')?;
   let pair = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
   match digits.len() {
      3 => {
         let one = |at: usize| u8::from_str_radix(&digits[at..at + 1], 16).map(|v| v * 17).ok();
         Some((one(0)?, one(1)?, one(2)?))
      },
      6 | 8 => Some((pair(0)?, pair(2)?, pair(4)?)),
      _ => None,
   }
}

/// `colour` with `opacity_percent` as its alpha, clamped to the glass floor.
/// An unreadable colour falls back to Mocha base at the same opacity.
#[must_use]
pub fn with_opacity(colour: &str, opacity_percent: u32) -> String {
   let percent = opacity_percent.clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
   let alpha = percent * 255 / MAX_GLASS_OPACITY;
   let (r, g, b) = rgb_of(colour).unwrap_or(FALLBACK_RGB);
   format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}")
}

/// The pop-out colour as the theme takes it: see-through by the glass
/// opacity when glass is on, fully solid when it is off.
#[must_use]
pub fn glass_popout(colour: &str, glass_on: bool, opacity_percent: u32) -> String {
   if glass_on {
      with_opacity(colour, opacity_percent)
   } else {
      with_opacity(colour, MAX_GLASS_OPACITY)
   }
}

/// The extra floating tokens at `colour`, as `--name: colour;` lines for the
/// theme's extra colours, which still win over these when the user names the
/// same token there. `colour` is the finished glass pop-out colour, so an
/// eight-digit see-through value keeps its alpha; anything unreadable falls
/// back to solid Mocha base.
#[must_use]
pub fn floating_lines(colour: &str) -> String {
   let trimmed = colour.trim().to_ascii_lowercase();
   let digits = trimmed.strip_prefix('#').unwrap_or_default();
   let shown = if digits.len() == 8 && rgb_of(&trimmed).is_some() {
      trimmed
   } else {
      with_opacity(&trimmed, MAX_GLASS_OPACITY)
   };
   EXTRA_FLOATING
      .iter()
      .map(|name| format!("--{name}: {shown};"))
      .collect::<Vec<_>>()
      .join("\n")
}

#[cfg(test)]
mod tests {
   use super::{
      EXTRA_FLOATING,
      MIN_GLASS_OPACITY,
      floating_lines,
      glass_popout,
      with_opacity,
   };

   #[test]
   fn opacity_clamps_to_the_glass_floor() {
      assert_eq!(with_opacity("#1e1e2e", 100), "#1e1e2eff");
      assert_eq!(with_opacity("#1e1e2e", MIN_GLASS_OPACITY), "#1e1e2ecc");
      assert_eq!(with_opacity("#1e1e2e", 0), "#1e1e2ecc");
      assert_eq!(with_opacity("#1e1e2e", 250), "#1e1e2eff");
   }

   #[test]
   fn alpha_in_the_box_is_replaced_by_the_setting() {
      assert_eq!(with_opacity("#31324480", 90), "#313244e5");
      assert_eq!(glass_popout("#31324480", false, 90), "#313244ff");
      assert_eq!(glass_popout("#313244", true, 85), "#313244d8");
   }

   #[test]
   fn short_and_bad_colours_fall_back_to_mocha() {
      assert_eq!(with_opacity("#abc", 100), "#aabbccff");
      assert_eq!(with_opacity("not a colour", 100), "#1e1e2eff");
      assert_eq!(with_opacity("", 80), "#1e1e2ecc");
   }

   #[test]
   fn floating_tokens_take_the_popout_colour() {
      let lines = floating_lines("#1e1e2eff");
      for name in EXTRA_FLOATING {
         assert!(lines.contains(&format!("--{name}: #1e1e2eff;")), "{name} missing");
      }
      assert_eq!(lines.lines().count(), EXTRA_FLOATING.len());
      // A see-through pop-out colour keeps its alpha on these tokens too.
      let glassy = floating_lines("#313244d8");
      assert!(glassy.contains("--background-floating: #313244d8;"), "{glassy}");
      let bad = floating_lines("nope");
      assert!(bad.contains("--background-floating: #1e1e2eff;"), "{bad}");
   }
}
