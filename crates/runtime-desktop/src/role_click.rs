//! Left clicks on the role pills in profiles, for `ui.hook-role-presses`
//! ([`phoenix_sigs::locate::role_click`]).
//!
//! [`name_detour`] reads the role a pill is for, and [`id_detour`] puts a
//! listener on the pill's div right after. The button that takes the role away
//! sits inside the pill and acts when the mouse goes up, so a press on it must
//! not count: [`remove_detour`] puts a listener on its div too. GPUI captures
//! from the outside in, so the pill clears [`ON_REMOVE`], then the button sets
//! it, and the pill reads it when the press bubbles back up.

use std::{
   cell::Cell,
   ffi::c_void,
   ptr,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::role_click;

use crate::{
   gpui::{
      RawDiv,
      RcFnVtbl,
   },
   modal,
};

/// `name(out, text, len, role) -> out`.
type NameFn = unsafe extern "C" fn(usize, usize, usize, u64) -> usize;
/// `id(out, div, &id) -> out`.
type IdFn = unsafe extern "C" fn(*mut RawDiv, usize, usize) -> *mut RawDiv;
/// `absolute(out, div) -> out`.
type AbsoluteFn = unsafe extern "C" fn(*mut RawDiv, usize) -> *mut RawDiv;

/// The `MouseButton` byte of `gpui::MouseDownEvent`, as in `double_click`.
const BUTTON: usize = 0x10;
const LEFT: u8 = 2;

static NAME: OnceLock<NameFn> = OnceLock::new();
static ID: OnceLock<IdFn> = OnceLock::new();
static ABSOLUTE: OnceLock<AbsoluteFn> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
   /// The role whose pill the next `id` call names.
   static NEXT: Cell<Option<u64>> = const { Cell::new(None) };
   /// Whether the press under way is on a remove button.
   static ON_REMOVE: Cell<bool> = const { Cell::new(false) };
}

static PILL_VTBL: RcFnVtbl = listener(pill_press as *const c_void);
static REMOVE_VTBL: RcFnVtbl = listener(remove_press as *const c_void);

/// A zero-sized listener, so GPUI never reads or frees its data.
const fn listener(call: *const c_void) -> RcFnVtbl {
   RcFnVtbl {
      drop_in_place: noop_drop as *const c_void,
      size:          0,
      align:         1,
      call_once:     call,
      call_mut:      call,
      call,
      extra:         ptr::null(),
   }
}

const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("role_click::role_click", || role_click::role_click(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("role click: {err}");
         return;
      },
   };
   // The remove button goes first: without its listener, a press on it would
   // count as one on the pill.
   // SAFETY: runs before Discord's threads, and each detour keeps the ABI of
   // the function it stands in for.
   unsafe {
      let Some(absolute) = crate::hook_call::<AbsoluteFn>(
         image,
         found.remove,
         remove_detour as *const () as usize,
         "role remove button",
      ) else {
         return;
      };
      let _ = ABSOLUTE.set(absolute);
      let Some(id) = crate::hook_call::<IdFn>(
         image,
         found.id,
         id_detour as *const () as usize,
         "role pill div",
      ) else {
         return;
      };
      let _ = ID.set(id);
      let Some(name) = crate::hook_call::<NameFn>(
         image,
         found.name,
         name_detour as *const () as usize,
         "role pill name",
      ) else {
         return;
      };
      let _ = NAME.set(name);
   }
   READY.store(true, Ordering::Release);
   log::info!("role click: hooked the pill at {:#x}", found.name);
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

unsafe extern "C" fn name_detour(out: usize, text: usize, len: usize, role: u64) -> usize {
   NEXT.set((on() && role != 0).then_some(role));
   // SAFETY: forwards to `name` with its arguments.
   unsafe { NAME.wait()(out, text, len, role) }
}

unsafe extern "C" fn id_detour(out: *mut RawDiv, div: usize, id: usize) -> *mut RawDiv {
   // SAFETY: forwards to `id` with its arguments.
   let named = unsafe { ID.wait()(out, div, id) };
   if let Some(role) = NEXT.take() {
      // SAFETY: `out` holds the div `id` just wrote, and only the pointer to
      // its boxed listeners is read, well inside it.
      modal::listen_mouse_down(unsafe { &mut *out }, role as *mut u8, &PILL_VTBL);
   }
   named
}

unsafe extern "C" fn remove_detour(out: *mut RawDiv, div: usize) -> *mut RawDiv {
   // SAFETY: forwards to `absolute` with its arguments.
   let placed = unsafe { ABSOLUTE.wait()(out, div) };
   if on() {
      // SAFETY: as in `id_detour`, for the div `absolute` just wrote.
      modal::listen_mouse_down(unsafe { &mut *out }, ptr::dangling_mut(), &REMOVE_VTBL);
   }
   placed
}

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
/// `data` is the role's id.
unsafe fn pill_press(
   data: *const u8,
   event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if !on() || !modal::hovered(hitbox, window) {
         return;
      }
      if phase == modal::PHASE_CAPTURE {
         ON_REMOVE.set(false);
         return;
      }
      // SAFETY: GPUI passes the live `MouseDownEvent`.
      if ON_REMOVE.get() || unsafe { event.add(BUTTON).read() } != LEFT {
         return;
      }
      phoenix_runtime::wasm_role_press(data as u64);
      // SAFETY: `app` is the live `&mut App` GPUI handed this listener.
      unsafe { modal::stop_propagation(app) };
   });
}

/// As [`pill_press`], for the button that takes the role away.
unsafe fn remove_press(
   _data: *const u8,
   _event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   _app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if phase == modal::PHASE_CAPTURE && modal::hovered(hitbox, window) {
         ON_REMOVE.set(true);
      }
   });
}
