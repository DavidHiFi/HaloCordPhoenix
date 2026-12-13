//! Makes the message bar's plus button open the file picker, and its right
//! click the menu, for the `upload-button` tweak
//! ([`phoenix_sigs::locate::upload_button`]).
//!
//! Discord's own toggle opens the picker for a double click, so
//! [`toggle_detour`] tells it a single click was one. The button has no right
//! click of its own: [`set_detour`] copies the pane handle the button gets and
//! [`child_detour`] puts a listener on the div around it, which presses the
//! button with [`MENU`] set.

use std::{
   cell::Cell,
   collections::HashMap,
   ffi::c_void,
   ptr,
   sync::{
      LazyLock,
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::upload_button;

use crate::{
   gpui::{
      RawDiv,
      RcFnVtbl,
   },
   modal,
};

/// `WeakEntity<ChatPaneView>`: its id, ref counts and type.
type Handle = [u64; 4];

/// `set(out, button, &handle) -> out`.
type SetFn = unsafe extern "C" fn(usize, usize, *const Handle) -> usize;
/// `child(out, div, button) -> out`.
type ChildFn = unsafe extern "C" fn(*mut RawDiv, usize, usize) -> *mut RawDiv;
/// `press(&handle, window, cx)`.
type PressFn = unsafe extern "C" fn(*const Handle, *const c_void, *mut u8);
/// `toggle(pane, clicks, window, cx)`.
type ToggleFn = unsafe extern "C" fn(usize, u64, usize, usize);

/// The `MouseButton` byte of `gpui::MouseDownEvent`, as in `double_click`.
const BUTTON: usize = 0x10;
const RIGHT: u8 = 3;
/// The click count Discord opens the menu for, and the one it opens the file
/// picker for.
const SINGLE: u64 = 1;
const DOUBLE: u64 = 2;
/// More panes than are ever open, past which the closed ones are dropped.
const MAX_PANES: usize = 256;

static SET: OnceLock<SetFn> = OnceLock::new();
static CHILD: OnceLock<ChildFn> = OnceLock::new();
static PRESS: OnceLock<PressFn> = OnceLock::new();
static TOGGLE: OnceLock<ToggleFn> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
/// Whether a button got its right click, without which the menu would be out
/// of reach.
static LISTENING: AtomicBool = AtomicBool::new(false);
/// Each drawn button's pane handle by entity id. A copy needs no count of its
/// own: the ref counts live as long as the app, and the press upgrades it.
static PANES: LazyLock<Mutex<HashMap<u64, Handle>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
   /// The pane whose button the next `child` call pushes.
   static NEXT: Cell<Option<u64>> = const { Cell::new(None) };
   /// Whether the press under way is for the menu.
   static MENU: Cell<bool> = const { Cell::new(false) };
}

static PRESS_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: noop_drop as *const c_void,
   size:          0,
   align:         1,
   call_once:     button_press as *const c_void,
   call_mut:      button_press as *const c_void,
   call:          button_press as *const c_void,
   extra:         ptr::null(),
};

const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("upload_button::upload_button", || {
      upload_button::upload_button(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("upload button: {err}");
         return;
      },
   };
   // SAFETY: the locator found `press` as the function the button's own click
   // handler calls with these arguments.
   let press = unsafe { std::mem::transmute::<usize, PressFn>(found.press) };
   let _ = PRESS.set(press);
   // SAFETY: runs before Discord's threads, and each detour keeps the ABI of
   // the function it stands in for.
   unsafe {
      let Some(toggle) = crate::hook::<ToggleFn>(
         image,
         found.toggle,
         toggle_detour as *const () as usize,
         "upload button click",
      ) else {
         return;
      };
      let _ = TOGGLE.set(toggle);
      let Some(child) = crate::hook_call::<ChildFn>(
         image,
         found.child,
         child_detour as *const () as usize,
         "upload button div",
      ) else {
         return;
      };
      let _ = CHILD.set(child);
      let Some(set) = crate::hook_call::<SetFn>(
         image,
         found.set,
         set_detour as *const () as usize,
         "upload button handler",
      ) else {
         return;
      };
      let _ = SET.set(set);
   }
   READY.store(true, Ordering::Release);
   log::info!("upload button: hooked its click at {:#x}", found.toggle);
}

pub fn ready() -> bool {
   READY.load(Ordering::Acquire)
}

pub fn enable(on: bool) {
   ON.store(on, Ordering::Release);
}

fn on() -> bool {
   ON.load(Ordering::Acquire)
}

/// The click count to hand Discord for `clicks`, or `None` to drop the click.
/// The second click of a double click is dropped, as the first one already
/// opened the picker.
const fn clicks_for(clicks: u64, on: bool, menu: bool) -> Option<u64> {
   if menu {
      Some(SINGLE)
   } else if !on {
      Some(clicks)
   } else if clicks >= DOUBLE {
      None
   } else {
      Some(DOUBLE)
   }
}

unsafe extern "C" fn toggle_detour(pane: usize, clicks: u64, window: usize, cx: usize) {
   let on = on() && LISTENING.load(Ordering::Acquire);
   if let Some(clicks) = clicks_for(clicks, on, MENU.get()) {
      // SAFETY: forwards to the toggle with its arguments.
      unsafe { TOGGLE.wait()(pane, clicks, window, cx) };
   }
}

unsafe extern "C" fn set_detour(out: usize, button: usize, handle: *const Handle) -> usize {
   if on() {
      // SAFETY: the caller passes its live handle, which `set` only copies.
      let handle = unsafe { handle.read_unaligned() };
      NEXT.set(note(handle));
   }
   // SAFETY: forwards to `set` with its arguments.
   unsafe { SET.wait()(out, button, handle) }
}

unsafe extern "C" fn child_detour(out: *mut RawDiv, div: usize, button: usize) -> *mut RawDiv {
   // SAFETY: forwards to `child` with its arguments.
   let pushed = unsafe { CHILD.wait()(out, div, button) };
   if let Some(pane) = NEXT.take() {
      // SAFETY: `out` holds the div `child` just wrote, and only the pointer
      // to its boxed listeners is read, well inside it.
      let listening =
         modal::listen_mouse_down(unsafe { &mut *out }, pane as *mut u8, &PRESS_VTBL);
      if listening {
         LISTENING.store(true, Ordering::Release);
      }
   }
   pushed
}

/// Keeps `handle` for its button's right click, and returns its entity id.
fn note(handle: Handle) -> Option<u64> {
   let id = handle[0];
   if id == 0 {
      return None;
   }
   let mut panes = PANES.lock().unwrap_or_else(PoisonError::into_inner);
   if panes.len() >= MAX_PANES && !panes.contains_key(&id) {
      panes.clear();
   }
   panes.insert(id, handle);
   drop(panes);
   Some(id)
}

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
/// `data` is the pane's entity id.
unsafe fn button_press(
   data: *const u8,
   event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if !on() || phase != modal::PHASE_CAPTURE || !modal::hovered(hitbox, window) {
         return;
      }
      // SAFETY: GPUI passes the live `MouseDownEvent`.
      if unsafe { event.add(BUTTON).read() } != RIGHT {
         return;
      }
      let handle = PANES
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .get(&(data as u64))
         .copied();
      let (Some(handle), Some(press)) = (handle, PRESS.get()) else {
         return;
      };
      MENU.set(true);
      // SAFETY: what the button's own click handler calls, with the window and
      // app GPUI handed this listener. It upgrades the handle and does nothing
      // once the pane is gone.
      unsafe { press(&raw const handle, window, app) };
      MENU.set(false);
      // SAFETY: `app` is the live `&mut App` GPUI handed this listener.
      unsafe { modal::stop_propagation(app) };
   });
}

#[cfg(test)]
mod tests {
   use super::{
      DOUBLE,
      SINGLE,
      clicks_for,
   };

   #[test]
   fn a_click_opens_the_picker_once() {
      assert_eq!(clicks_for(1, true, false), Some(DOUBLE));
      assert_eq!(clicks_for(2, true, false), None);
      assert_eq!(clicks_for(3, true, false), None);
   }

   #[test]
   fn a_right_click_opens_the_menu() {
      assert_eq!(clicks_for(1, true, true), Some(SINGLE));
      assert_eq!(clicks_for(2, true, true), Some(SINGLE));
   }

   #[test]
   fn clicks_are_untouched_while_off() {
      assert_eq!(clicks_for(1, false, false), Some(1));
      assert_eq!(clicks_for(2, false, false), Some(2));
   }
}
