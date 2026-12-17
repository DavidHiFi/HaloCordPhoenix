//! Zooming in the media viewer with the plain wheel, for the
//! `viewer-wheel-zoom` tweak ([`phoenix_sigs::locate::viewer_wheel`]).
//!
//! The viewer's wheel listener zooms around the pointer while Ctrl is down
//! and pans a zoomed picture otherwise. While a plugin holds the tweak, the
//! listener sees Ctrl the other way round for a wheel that turns in lines, so
//! the wheel zooms and Ctrl with the wheel pans. A trackpad scrolls in pixels
//! and keeps panning with two fingers.
//!
//! `viewer-zoom-speed-N` scales the turn of a wheel that is about to zoom.

use std::{
   ffi::c_void,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         AtomicI16,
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
/// The zoom's speed in percent of Discord's, the other way round below zero.
static SPEED: AtomicI16 = AtomicI16::new(100);

/// The two `f32` of a `ScrollDelta`, across and down.
const DELTA: [usize; 2] = [4, 8];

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

pub fn set_speed(percent: Option<i16>) {
   SPEED.store(percent.unwrap_or(100), Ordering::Release);
}

/// `event` with Ctrl the other way round when `swap` is set, and its turn at `speed` percent when
/// it zooms. None when nothing changes, as for a trackpad, which scrolls in pixels.
fn changed(mut event: Event, swap: bool, speed: i16) -> Option<Event> {
   if event[DELTA_TAG] != DELTA_LINES {
      return None;
   }
   if swap {
      event[CONTROL] = u8::from(event[CONTROL] == 0);
   }
   let scaled = event[CONTROL] != 0 && speed != 100;
   if scaled {
      for at in DELTA {
         let mut turn = [0; 4];
         turn.copy_from_slice(&event[at..at + 4]);
         let turn = f32::from_ne_bytes(turn) * f32::from(speed) / 100.0;
         event[at..at + 4].copy_from_slice(&turn.to_ne_bytes());
      }
   }
   (swap || scaled).then_some(event)
}

unsafe extern "C" fn detour(
   this: *mut u8,
   event: *const u8,
   phase: u8,
   hitbox: *const c_void,
   window: *mut u8,
   app: *mut u8,
) {
   let swap = ON.load(Ordering::Acquire);
   let speed = SPEED.load(Ordering::Acquire);
   let copy = if (swap || speed != 100) && !event.is_null() {
      // SAFETY: GPUI passes a live `ScrollWheelEvent`, EVENT_SIZE bytes.
      changed(unsafe { event.cast::<Event>().read_unaligned() }, swap, speed)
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
      changed,
   };

   fn event(tag: u8, control: u8) -> super::Event {
      let mut event = [7; EVENT_SIZE];
      event[DELTA_TAG] = tag;
      event[CONTROL] = control;
      event
   }

   fn turned(control: u8, turn: f32) -> super::Event {
      let mut event = event(DELTA_LINES, control);
      event[4..8].copy_from_slice(&turn.to_ne_bytes());
      event[8..12].copy_from_slice(&turn.to_ne_bytes());
      event
   }

   #[test]
   fn a_wheel_swaps_ctrl_and_nothing_else() {
      assert_eq!(changed(event(DELTA_LINES, 0), true, 100), Some(event(DELTA_LINES, 1)));
      assert_eq!(changed(event(DELTA_LINES, 1), true, 100), Some(event(DELTA_LINES, 0)));
   }

   #[test]
   fn a_trackpad_is_left_alone() {
      assert_eq!(changed(event(0, 0), true, 50), None);
      assert_eq!(changed(event(0, 1), true, 50), None);
   }

   #[test]
   fn only_a_wheel_that_zooms_changes_speed() {
      assert_eq!(changed(turned(0, 3.0), true, 50), Some(turned(1, 1.5)));
      assert_eq!(changed(turned(1, 3.0), true, 50), Some(turned(0, 3.0)));
      assert_eq!(changed(turned(1, 3.0), false, -200), Some(turned(1, -6.0)));
      assert_eq!(changed(turned(0, 3.0), false, 50), None);
      assert_eq!(changed(turned(1, 3.0), false, 100), None);
   }
}
