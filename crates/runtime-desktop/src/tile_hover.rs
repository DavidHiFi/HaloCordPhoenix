//! Which call tile the pointer is on, so its animated banner plays only while
//! someone looks at it ([`crate::voice_tiles`]).

use std::{
   ffi::c_void,
   panic,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
   },
   time::Duration,
};

use crate::{
   accessories::invalidate_discord_windows,
   gpui::{
      self,
      RawDiv,
      RcFnVtbl,
   },
   panel_menu,
};

/// How long the window may hear nothing while the pointer moves elsewhere.
const QUIET_MS: u64 = 150;

/// The tile under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hover {
   user:   u64,
   /// Left, top, width and height in window pixels.
   bounds: [f32; 4],
   /// When a move last reached the tile, and where the system cursor was.
   moved:  u64,
   cursor: Option<[i32; 2]>,
}

static HOVER: Mutex<Option<Hover>> = Mutex::new(None);

fn hover() -> MutexGuard<'static, Option<Hover>> {
   HOVER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the pointer is on `user`'s tile.
pub fn over(user: u64) -> bool {
   hover().is_some_and(|held| held.user == user)
}

/// Follows the pointer over `div`, which fills `user`'s tile.
pub fn track(div: &mut RawDiv, user: u64) {
   if user != 0 {
      panel_menu::hear_moves(div, user, &MOVE_VTBL);
   }
}

static MOVE_VTBL: RcFnVtbl = RcFnVtbl::zst(on_move as *const c_void);

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
unsafe fn on_move(
   data: *const u8,
   event: *const u8,
   phase: u8,
   hitbox: *const c_void,
   _window: *const c_void,
   _app: *mut u8,
) {
   let _ = panic::catch_unwind(|| {
      // SAFETY: GPUI's own arguments.
      let Some((position, bounds)) = (unsafe { panel_menu::moved_to(event, phase, hitbox) }) else {
         return;
      };
      let now = Hover {
         user: data as u64,
         bounds,
         moved: gpui::now_ms(),
         cursor: panel_menu::cursor(),
      };
      let mut held = hover();
      let was = *held;
      *held = heard(was, now, position);
      let is = *held;
      drop(held);
      if was.map(|held| held.user) != is.map(|held| held.user) {
         invalidate_discord_windows();
         if was.is_none() {
            watch();
         }
      }
   });
}

/// The tile the pointer is on after moving to `position`, told by the tile in
/// `tile`. Someone may have two tiles in a window, so a tile the pointer is
/// not on only ends a hover once the pointer has left the one it was on.
fn heard(held: Option<Hover>, tile: Hover, position: [f32; 2]) -> Option<Hover> {
   if panel_menu::inside(position, tile.bounds) {
      return Some(tile);
   }
   held.filter(|held| held.user != tile.user || panel_menu::inside(position, held.bounds))
}

/// Ends the hover when the pointer moves without its window hearing of it, as
/// when it left the window, until no tile is under it.
fn watch() {
   let _ = std::thread::Builder::new()
      .name("halocord-tile-hover".to_owned())
      .spawn(|| {
         loop {
            std::thread::sleep(Duration::from_millis(QUIET_MS));
            let now = panel_menu::cursor();
            let mut held = hover();
            let Some(tile) = *held else {
               return;
            };
            if gpui::now_ms().saturating_sub(tile.moved) > QUIET_MS
               && now.is_some()
               && now != tile.cursor
            {
               *held = None;
               drop(held);
               invalidate_discord_windows();
               return;
            }
         }
      });
}

#[cfg(test)]
mod tests {
   use super::*;

   fn tile(user: u64, left: f32) -> Hover {
      Hover {
         user,
         bounds: [left, 0.0, 100.0, 60.0],
         moved: 0,
         cursor: None,
      }
   }

   #[test]
   fn the_tile_under_the_pointer_is_hovered() {
      let first = heard(None, tile(1, 0.0), [50.0, 30.0]);
      assert_eq!(first, Some(tile(1, 0.0)));
      assert_eq!(heard(first, tile(2, 100.0), [150.0, 30.0]), Some(tile(2, 100.0)));
      assert_eq!(heard(first, tile(1, 0.0), [150.0, 30.0]), None);
      assert_eq!(heard(None, tile(1, 0.0), [50.0, 90.0]), None);
   }

   #[test]
   fn anothers_tile_ends_no_hover() {
      let held = Some(tile(1, 0.0));
      assert_eq!(heard(held, tile(2, 100.0), [50.0, 30.0]), held);
      // The same person's second tile, elsewhere in the window.
      assert_eq!(heard(held, tile(1, 300.0), [50.0, 30.0]), held);
   }
}
