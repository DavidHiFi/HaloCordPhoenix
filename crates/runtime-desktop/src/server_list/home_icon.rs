//! The HaloCord icon on Home, the server list's first entry, over Discord's
//! logo: HaloCord's dark tile with its white Clyde and blue edge glow.
//!
//! The tile covers Discord's whole button, which lights up under it on hover
//! and while DMs are open, so none of that shows around the tile. A press,
//! hover or tooltip still lands on Home. The tile hides Home's count too, so
//! it draws the count again in its own corner. Window settings' icon choice
//! picks the glow, and "Discord" brings Discord's logo back.

use std::ptr;

use crate::{
   gpui::{
      self,
      RawAnyElement,
      gpui_px,
      h_row,
      push_any,
      push_div,
      style_div,
      svg_any,
      v_stack,
      write_any,
   },
   window::Icon,
};

/// HaloCord's Clyde, drawn white on the tile.
const CLYDE: &str = include_str!("halocord-clyde.svg");
/// Home's button in Discord's rail with the ring around it, measured on the
/// live client.
const TILE_PX: f32 = 48.0;
const RADIUS_PX: f32 = 16.0;
/// The ring's width on each side of the button. Home's entry has no room for
/// it, and the entry's height changes, but the button always ends the entry.
const RING_PX: f32 = 4.0;
/// Clyde fills three fifths of the tile, as in the app icon.
const CLYDE_PX: f32 = 28.8;
const GLOW_PX: f32 = 1.5;
/// Colours sampled from the 256 px app icon.
const TILE: u32 = 0xFF1D_1D1D;
const TILE_HOVER: u32 = 0xFF2A_2A2C;
const WHITE: u32 = 0xFFFF_FDFF;
/// Mocha's red behind the count, and its crust for the number.
const COUNT: u32 = 0xFFF3_8BA8;
const COUNT_TEXT: u32 = 0xFF11_111B;
/// The largest count written out, as on Discord's own badges.
const COUNT_MAX: u32 = 99;
const ALIGN_FLEX_END: u8 = 3;
const ALIGN_CENTER: u8 = 4;
const JUSTIFY_CENTER: u8 = 4;

/// The edge glow for the chosen app icon, or nothing when Home keeps
/// Discord's logo.
fn glow(icon: Icon) -> Option<u32> {
   match icon {
      Icon::Discord => None,
      // Each icon's own edge: HaloCord's green, MochaCord's blue and the
      // gradient's mauve end.
      Icon::Halo => Some(0xD9A6_E3A1),
      Icon::Mocha | Icon::Custom => Some(0xD995_B8F5),
      Icon::Gradient => Some(0xD9CB_A6F7),
   }
}

/// What the tile's corner says for `count`, or nothing at zero.
fn count_text(count: u32) -> Option<String> {
   match count {
      0 => None,
      1..=COUNT_MAX => Some(count.to_string()),
      _ => Some(format!("{COUNT_MAX}+")),
   }
}

/// Lays the HaloCord tile over Home's element in `sret`. Everything is built
/// before Home moves, so nothing that can fail runs while `sret` is empty.
pub(super) fn wear(sret: *mut RawAnyElement) {
   let Some(glow) = glow(crate::window::load().icon) else {
      return;
   };
   let Some(path) = crate::icons::register(CLYDE) else {
      return;
   };
   let Some(mut clyde) = svg_any(path, gpui_px(CLYDE_PX), gpui::argb_to_hsla(WHITE)) else {
      return;
   };
   let Some(mut tile) = h_row(0.0, false) else {
      return;
   };
   style_div(&mut tile, |s| {
      s.lengths(&s.at.size, gpui_px(TILE_PX));
      s.lengths(&s.at.corner_radii, gpui_px(RADIUS_PX));
      s.lengths(&s.at.border_widths, gpui_px(GLOW_PX));
      s.hsla(s.at.border_color, gpui::argb_to_hsla(glow));
      s.solid_background(gpui::argb_to_hsla(TILE));
      s.set(s.at.align_items, ALIGN_CENTER);
      s.set(s.at.justify_content, JUSTIFY_CENTER);
      s.float(s.at.flex_shrink, 0.0);
   });
   #[cfg(x86_desktop)]
   gpui::hover_style(&mut tile, "sunbird-home-tile", |s| {
      s.solid_background(gpui::argb_to_hsla(TILE_HOVER));
      s.hsla(s.at.border_color, gpui::argb_to_hsla(glow | 0xFF00_0000));
   });
   if !push_any(&mut tile, &mut clyde) {
      return;
   }
   if let Some(text) = count_text(crate::counts::home())
      && let Some(count) = super::badge(
         &text,
         gpui::argb_to_hsla(COUNT),
         gpui::argb_to_hsla(COUNT_TEXT),
      )
   {
      tile = push_div(tile, count);
   }
   let Some(mut cover) = h_row(0.0, false) else {
      return;
   };
   style_div(&mut cover, |s| {
      s.set(s.at.position, gpui::POSITION_ABSOLUTE);
      s.lengths(&s.at.inset, gpui_px(0.0));
      s.set(s.at.align_items, ALIGN_FLEX_END);
      s.set(s.at.justify_content, JUSTIFY_CENTER);
   });
   let cover = push_div(cover, tile);
   let Some(mut wrap) = v_stack(0.0) else {
      return;
   };
   style_div(&mut wrap, |s| {
      s.set(s.at.align_items, ALIGN_CENTER);
      s.lengths(&[s.at.padding[0], s.at.padding[2]], gpui_px(RING_PX));
   });
   // SAFETY: moves Home's element out of `sret`, which gets it back or the
   // wrapper holding it.
   let mut home = unsafe { ptr::read(sret) };
   if !push_any(&mut wrap, &mut home) {
      // SAFETY: puts back the element read above, which nothing took.
      unsafe { ptr::write(sret, home) };
      return;
   }
   write_any(push_div(wrap, cover), sret);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn every_halocord_icon_wears_the_tile_and_discord_keeps_its_logo() {
      assert_eq!(glow(Icon::Discord), None);
      assert!(glow(Icon::Mocha).is_some());
      assert!(glow(Icon::Custom).is_some());
      assert_ne!(glow(Icon::Halo), glow(Icon::Mocha));
      assert_ne!(glow(Icon::Gradient), glow(Icon::Mocha));
   }

   #[test]
   fn the_count_is_written_like_discords_badges() {
      assert_eq!(count_text(0), None);
      assert_eq!(count_text(1).as_deref(), Some("1"));
      assert_eq!(count_text(99).as_deref(), Some("99"));
      assert_eq!(count_text(100).as_deref(), Some("99+"));
   }

   #[test]
   fn clyde_is_an_svg_the_icon_loader_takes() {
      assert!(CLYDE.contains("<svg"));
      assert!(CLYDE.len() < 64 * 1024);
   }
}
