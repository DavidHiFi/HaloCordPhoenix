//! Zooming in the media viewer with the plain wheel, for the
//! `viewer-wheel-zoom` tweak ([`phoenix_sigs::locate::viewer_wheel`]).
//!
//! The viewer's wheel listener zooms around the pointer while Ctrl is down
//! and pans a zoomed picture otherwise. While a plugin holds the tweak, the
//! listener sees Ctrl the other way round for a wheel that turns in lines, so
//! the wheel zooms and Ctrl with the wheel pans. A trackpad scrolls in pixels
//! and keeps panning with two fingers.

use std::{
   ffi::c_void,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::viewer_wheel::{
   self,
   CONTROL,
   DELTA_LINES,
   DELTA_TAG,
};

/// `(self, &ScrollWheelEvent, phase, hitbox, &mut Window, &mut App)`.
type ListenerFn =
   unsafe extern "C" fn(*mut u8, *const u8, u8, *const c_void, *mut u8, *mut u8);

/// The size of a `ScrollWheelEvent`, as in `wheel`.
const EVENT_SIZE: usize = 0x1C;
type Event = [u8; EVENT_SIZE];

static LISTENER: OnceLock<ListenerFn> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);

/// Hooks the listener from [`crate::prepare`], before Discord's threads run.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("viewer_wheel::viewer_wheel", || {
      viewer_wheel::viewer_wheel(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("viewer wheel zoom: {err}");
         return;
      },
   };
   // SAFETY: runs before Discord's threads, and the detour has the
   // listener's ABI.
   match unsafe { image.hook_entry(found, detour as *const () as usize) } {
      Ok(trampoline) => {
         // SAFETY: the trampoline replays the displaced instructions and
         // continues in the listener.
         let listener = unsafe { std::mem::transmute::<usize, ListenerFn>(trampoline) };
         let _ = LISTENER.set(listener);
         log::info!("viewer wheel zoom: hooked @ {found:#x}");
      },
      Err(err) => log::warn!("viewer wheel zoom: {err}"),
   }
}

pub fn ready() -> bool {
   LISTENER.get().is_some()
}

pub fn enable(on: bool) {
   ON.store(on, Ordering::Release);
}

/// `event` with Ctrl the other way round, or none when it scrolls in pixels.
fn swapped(mut event: Event) -> Option<Event> {
   if event[DELTA_TAG] != DELTA_LINES {
      return None;
   }
   event[CONTROL] = u8::from(event[CONTROL] == 0);
   Some(event)
}

unsafe extern "C" fn detour(
   this: *mut u8,
   event: *const u8,
   phase: u8,
   hitbox: *const c_void,
   window: *mut u8,
   app: *mut u8,
) {
   let copy = if ON.load(Ordering::Acquire) && !event.is_null() {
      // SAFETY: GPUI passes a live `ScrollWheelEvent`, EVENT_SIZE bytes.
      swapped(unsafe { event.cast::<Event>().read_unaligned() })
   } else {
      None
   };
   // Discord reads the event's floats, so the copy keeps their alignment.
   let copy = copy.map(Aligned);
   let event = copy.as_ref().map_or(event, |copy| copy.0.as_ptr());
   // SAFETY: the listener with GPUI's arguments, and a copy that outlives the
   // call in place of the event.
   unsafe { LISTENER.wait()(this, event, phase, hitbox, window, app) }
}

#[repr(align(8))]
struct Aligned(Event);

#[cfg(test)]
mod tests {
   use super::{
      CONTROL,
      DELTA_LINES,
      DELTA_TAG,
      EVENT_SIZE,
      swapped,
   };

   fn event(tag: u8, control: u8) -> super::Event {
      let mut event = [7; EVENT_SIZE];
      event[DELTA_TAG] = tag;
      event[CONTROL] = control;
      event
   }

   #[test]
   fn a_wheel_swaps_ctrl_and_nothing_else() {
      assert_eq!(swapped(event(DELTA_LINES, 0)), Some(event(DELTA_LINES, 1)));
      assert_eq!(swapped(event(DELTA_LINES, 1)), Some(event(DELTA_LINES, 0)));
   }

   #[test]
   fn a_trackpad_is_left_alone() {
      assert_eq!(swapped(event(0, 0)), None);
      assert_eq!(swapped(event(0, 1)), None);
   }
}
