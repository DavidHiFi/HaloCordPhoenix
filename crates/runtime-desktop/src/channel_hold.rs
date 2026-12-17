//! Keeps the channel list where it is while you click or scroll in it.
//!
//! Discord brings the channel you join into view with an animated scroll. In a
//! long list the target it works out can be far past a row that is already on
//! screen, so the list runs away to the bottom. A channel you just clicked in
//! the list is on screen by definition, so a long scroll right after a click or
//! wheel turn in the list is dropped. Every other scroll goes ahead: short ones,
//! and those from the quick switcher, a link or a keybind.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::channel::{
   self,
   ChannelReveal,
};

type ScrollFn =
   unsafe extern "C" fn(*mut c_void, *const *const u8, f64, *mut c_void, *mut c_void);

/// How long after a click or wheel turn the list is held: joining a voice
/// channel takes a moment to select its row.
const HOLD: Duration = Duration::from_millis(2000);

static REVEAL: OnceLock<ChannelReveal> = OnceLock::new();
/// When and where the last click or wheel turn landed, in window pixels.
static TOUCH: Mutex<Option<(Instant, f32, f32)>> = Mutex::new(None);

pub fn touched(x: f32, y: f32) {
   *TOUCH.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), x, y));
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("channel::channel_reveal", || channel::channel_reveal(ix))
   {
      Ok(found) => found,
      Err(err) => {
         log::warn!("channel hold: {err}");
         return;
      },
   };
   let _ = REVEAL.set(found);
   // SAFETY: the locator matched this call and its arguments, and it runs
   // before Discord draws.
   match unsafe { image.hook_call(found.site, &[], scroll as *const () as usize) } {
      Ok(()) => log::info!("channel hold: installed"),
      Err(err) => log::warn!("channel hold: {err}"),
   }
}

/// Whether to drop a scroll from `current` to `target` in a list at `bounds`,
/// `x, y, width, height`, with the last touch at `touch`.
fn holds(bounds: [f32; 4], current: f64, target: f64, touch: (f32, f32)) -> bool {
   let [x, y, width, height] = bounds;
   if !bounds.iter().all(|side| side.is_finite()) || width <= 0.0 || height <= 0.0 {
      return false;
   }
   let inside = (x..x + width).contains(&touch.0) && (y..y + height).contains(&touch.1);
   inside && (target - current).abs() > f64::from(height) / 2.0
}

unsafe extern "C" fn scroll(
   id: *mut c_void,
   handle: *const *const u8,
   target: f64,
   window: *mut c_void,
   app: *mut c_void,
) {
   let found = REVEAL.wait();
   let touch = *TOUCH.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some((when, x, y)) = touch
      && when.elapsed() < HOLD
   {
      // SAFETY: the native routine read both fields through this handle just
      // before this call, on this thread.
      let (current, bounds) = unsafe {
         let list = *handle;
         (
            list.add(found.offset).cast::<f64>().read_unaligned(),
            list.add(found.bounds).cast::<[f32; 4]>().read_unaligned(),
         )
      };
      if holds(bounds, current, target, (x, y)) {
         log::info!("channel hold: kept the list at {current:.0}, Discord wanted {target:.0}");
         return;
      }
   }
   // SAFETY: the native call with its own arguments.
   unsafe {
      std::mem::transmute::<usize, ScrollFn>(found.scroll)(id, handle, target, window, app);
   }
}

#[cfg(test)]
mod tests {
   use super::holds;

   const LIST: [f32; 4] = [72.0, 100.0, 240.0, 800.0];

   #[test]
   fn a_long_jump_after_a_click_in_the_list_is_dropped() {
      assert!(holds(LIST, 900.0, 9000.0, (150.0, 400.0)));
      assert!(holds(LIST, 9000.0, 900.0, (150.0, 400.0)));
   }

   #[test]
   fn a_short_nudge_goes_ahead() {
      assert!(!holds(LIST, 900.0, 960.0, (150.0, 400.0)));
   }

   #[test]
   fn a_click_elsewhere_still_brings_the_channel_into_view() {
      assert!(!holds(LIST, 900.0, 9000.0, (600.0, 400.0)));
      assert!(!holds(LIST, 900.0, 9000.0, (150.0, 950.0)));
   }

   #[test]
   fn an_unmeasured_list_is_left_alone() {
      assert!(!holds([0.0; 4], 0.0, 9000.0, (0.0, 0.0)));
      assert!(!holds([f32::NAN; 4], 0.0, 9000.0, (0.0, 0.0)));
   }
}
