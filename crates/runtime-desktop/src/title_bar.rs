//! Plugin buttons in the title bar row, the `title-bar` slot.
//!
//! With Windows' own titlebar on, Discord's title row hides but its holder
//! keeps the row's height, an empty strip over the content. The buttons draw
//! in that strip, right-aligned like a header bar. Where the strip is not
//! there to draw in, they go to the channel header toolbar instead, so a
//! plugin's button never goes missing.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicUsize,
      Ordering,
   },
};

use crate::{
   accessories,
   composer::buttons,
   gpui::{
      RawDiv,
      W_FULL,
      gpui_px,
      h_row,
      push_any,
      push_div,
      style_div,
   },
   toolbar,
   window,
};

/// The strip Discord's title row leaves, measured on the running client.
pub const STRIP_PX: f32 = 32.0;
/// The header bar's icons and the boxes around them.
const ICON_PX: f32 = 18.0;
const CELL_PX: f32 = 24.0;
const GAP_PX: f32 = 8.0;
/// Between the last button and the window's edge.
const EDGE_PX: f32 = 8.0;
/// `JustifyContent::FlexEnd`, and `AlignItems` / `JustifyContent::Center`.
const JUSTIFY_END: u8 = 3;
const ALIGN_CENTER: u8 = 4;
const JUSTIFY_CENTER: u8 = 4;

struct Entry {
   button: buttons::Button,
   /// The same icon for the channel header, which draws Mana icons by number.
   glyph:  Option<u16>,
   /// The owning plugin's name, so the row keeps one order whichever plugin
   /// starts first.
   owner:  String,
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
/// How many buttons the strip last drew, for the drag hit test.
static DRAWN: AtomicUsize = AtomicUsize::new(0);

/// Whether the buttons have anywhere to draw on this build.
pub fn ready() -> bool {
   window::title_row_hooked() || toolbar::ready()
}

/// Adds or replaces the button with `button.id` and redraws.
pub fn set(button: buttons::Button, glyph: Option<u16>, owner: String) {
   let (id, label) = (button.id, button.label.clone());
   {
      let mut entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
      let entry = Entry {
         button,
         glyph,
         owner,
      };
      match entries.iter_mut().find(|known| known.button.id == id) {
         Some(known) => *known = entry,
         None => entries.push(entry),
      }
      entries.sort_by(|a, b| (&a.owner, a.button.id).cmp(&(&b.owner, b.button.id)));
   }
   if window::title_bar_buttons() {
      accessories::invalidate_discord_windows();
   } else if let Some(glyph) = glyph {
      toolbar::set(id, glyph, label, 0);
   }
}

/// Stops drawing the button `id`, wherever it is.
pub fn remove(id: u64) {
   ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .retain(|entry| entry.button.id != id);
   // Redraws the strip too.
   toolbar::remove(id);
}

/// Moves every button between the strip and the channel header after the
/// window settings changed.
pub fn reroute() {
   let in_strip = window::title_bar_buttons();
   let known = ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .iter()
      .map(|entry| (entry.button.id, entry.glyph, entry.button.label.clone()))
      .collect::<Vec<_>>();
   for (id, glyph, label) in known {
      match glyph {
         Some(glyph) if !in_strip => toolbar::set(id, glyph, label, 0),
         _ => toolbar::remove(id),
      }
   }
}

/// Discord's hidden title row, `row`, inside the strip with the plugin
/// buttons in one cluster at its right end, under the caption buttons. The
/// row keeps its place in the tree so Discord's own state stays put. Without
/// buttons to draw, the row comes back alone and nothing in the strip is
/// clickable.
pub fn place(row: RawDiv) -> RawDiv {
   DRAWN.store(0, Ordering::Release);
   if !window::title_bar_buttons() {
      return row;
   }
   let mut cells = ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .iter()
      .filter_map(|entry| buttons::title_cell(&entry.button, ICON_PX, (CELL_PX - ICON_PX) / 2.0))
      .collect::<Vec<_>>();
   if cells.is_empty() {
      return row;
   }
   let (Some(mut bar), Some(mut cluster)) = (h_row(0.0, false), h_row(GAP_PX, false)) else {
      return row;
   };
   style_div(&mut bar, |s| {
      s.length(s.at.size[0], W_FULL);
      s.length(s.at.size[1], gpui_px(STRIP_PX));
      s.length(s.at.padding[1], gpui_px(EDGE_PX));
      s.set(s.at.justify_content, JUSTIFY_END);
      s.set(s.at.align_items, ALIGN_CENTER);
      s.float(s.at.flex_shrink, 0.0);
   });
   style_div(&mut cluster, |s| {
      s.set(s.at.align_items, ALIGN_CENTER);
      s.float(s.at.flex_shrink, 0.0);
   });
   let mut drawn = 0;
   for cell in &mut cells {
      // Each button sits in a box of its own, so a wide tooltip wrapper can
      // never push the next one along.
      let Some(mut slot) = h_row(0.0, false) else {
         continue;
      };
      style_div(&mut slot, |s| {
         s.lengths(&s.at.size, gpui_px(CELL_PX));
         s.lengths(&s.at.max_size, gpui_px(CELL_PX));
         s.set(s.at.align_items, ALIGN_CENTER);
         s.set(s.at.justify_content, JUSTIFY_CENTER);
         s.float(s.at.flex_shrink, 0.0);
      });
      if push_any(&mut slot, cell) {
         cluster = push_div(cluster, slot);
         drawn += 1;
      }
   }
   DRAWN.store(drawn, Ordering::Release);
   push_div(push_div(bar, row), cluster)
}

/// Whether a press at `(x, y)` in a client area `width` wide drags the window:
/// the strip, apart from the buttons the last frame drew in it. All in
/// physical pixels, at `scale` to a layout pixel.
pub fn drags(x: i32, y: i32, width: i32, scale: f32) -> bool {
   drags_with(DRAWN.load(Ordering::Acquire), x, y, width, scale)
}

/// The width `count` buttons take at the strip's right end.
fn cluster_px(count: usize) -> f32 {
   if count == 0 {
      return 0.0;
   }
   #[expect(clippy::cast_precision_loss, reason = "a handful of buttons")]
   let count = count as f32;
   count.mul_add(CELL_PX, (count - 1.0) * GAP_PX) + EDGE_PX
}

/// Where button `index` of `count` starts and ends across a strip `width`
/// layout pixels wide: one cluster against the right edge, a gap apart.
fn cell_span(index: usize, count: usize, width: f32) -> (f32, f32) {
   #[expect(clippy::cast_precision_loss, reason = "a handful of buttons")]
   let index = index as f32;
   let left = index.mul_add(CELL_PX + GAP_PX, width - cluster_px(count));
   (left, left + CELL_PX)
}

#[expect(
   clippy::cast_precision_loss,
   reason = "window coordinates are far below 2^23"
)]
fn drags_with(count: usize, x: i32, y: i32, width: i32, scale: f32) -> bool {
   count > 0
      && y >= 0
      && (y as f32) < STRIP_PX * scale
      && (x as f32) < cell_span(0, count, width as f32 / scale).0 * scale
}

#[cfg(test)]
mod tests {
   use super::{
      CELL_PX,
      EDGE_PX,
      GAP_PX,
      ICON_PX,
      STRIP_PX,
      cell_span,
      cluster_px,
      drags_with,
   };

   #[test]
   fn the_buttons_fit_the_strip_discord_leaves() {
      assert!(CELL_PX <= STRIP_PX);
      assert!(ICON_PX <= CELL_PX);
      assert!(GAP_PX > 0.0);
   }

   #[test]
   fn the_cluster_grows_by_a_cell_and_a_gap() {
      assert!(cluster_px(0).abs() < f32::EPSILON);
      assert!((cluster_px(1) - 32.0).abs() < f32::EPSILON);
      assert!((cluster_px(6) - 192.0).abs() < f32::EPSILON);
   }

   #[test]
   fn the_buttons_sit_evenly_in_one_cluster_at_the_right_edge() {
      let width = 1280.0;
      for count in 1..=8 {
         let last = cell_span(count - 1, count, width);
         assert!((width - EDGE_PX - last.1).abs() < f32::EPSILON);
         for index in 1..count {
            let gap = cell_span(index, count, width).0 - cell_span(index - 1, count, width).1;
            assert!((gap - GAP_PX).abs() < f32::EPSILON, "{count} buttons, gap {gap}");
         }
      }
   }

   #[test]
   fn the_strip_drags_beside_the_buttons_and_presses_on_them() {
      assert!(drags_with(6, 100, 10, 1280, 1.0));
      assert!(drags_with(6, 1087, 31, 1280, 1.0));
      assert!(!drags_with(6, 1088, 10, 1280, 1.0));
      assert!(!drags_with(6, 1279, 10, 1280, 1.0));
   }

   #[test]
   fn nothing_is_drawn_above_the_dm_button_so_it_drags() {
      assert!(drags_with(6, 0, 10, 1280, 1.0));
      assert!(drags_with(6, 71, 31, 1280, 1.0));
      assert!(drags_with(2, 10, 10, 1920, 1.5));
   }

   #[test]
   fn content_under_the_strip_never_drags() {
      assert!(!drags_with(6, 100, 32, 1280, 1.0));
      assert!(!drags_with(6, 100, -1, 1280, 1.0));
   }

   #[test]
   fn the_strip_follows_the_display_scale() {
      assert!(drags_with(2, 108, 47, 1920, 1.5));
      assert!(!drags_with(2, 108, 48, 1920, 1.5));
      assert!(drags_with(2, 1823, 10, 1920, 1.5));
      assert!(!drags_with(2, 1824, 10, 1920, 1.5));
   }

   #[test]
   fn without_buttons_the_hit_test_stays_discords() {
      assert!(!drags_with(0, 100, 10, 1280, 1.0));
   }
}
