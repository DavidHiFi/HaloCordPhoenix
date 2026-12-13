//! Left clicks on the role pills in profiles, for `ui.hook-role-presses`
//! ([`phoenix_sigs::locate::role_click`]).
//!
//! [`name_detour`] reads the role a pill is for, and [`id_detour`] puts a
//! listener on the pill's div right after. The button that takes the role away
//! sits inside the pill and acts when the mouse goes up, so a press on it must
//! not count: [`remove_detour`] puts a listener on its div too. GPUI captures
//! from the outside in, so the pill clears [`ON_REMOVE`], then the button sets
//! it, and the pill reads it when the press bubbles back up.
//!
//! The member list's role headings take the same press
//! ([`phoenix_sigs::locate::member_heading`]). [`heading_detour`] reads the
//! role a heading is for, and the row's element gets the listener when
//! [`div_detour`] or [`node_detour`] makes it.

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
use phoenix_sigs::locate::{
   member_heading,
   role_click,
};

use crate::{
   gpui::{
      self,
      RawAnyElement,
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
/// `heading(id, len, &title, count, ..) -> node`, with eight more on the stack.
type HeadingFn = unsafe extern "C" fn(
   *const u8,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> usize;
/// `into_any(out, div) -> out`.
type DivFn = unsafe extern "C" fn(*mut RawAnyElement, *mut RawDiv) -> *mut RawAnyElement;
/// `into_any(out, node) -> out`.
type NodeFn = unsafe extern "C" fn(*mut RawAnyElement, usize) -> *mut RawAnyElement;

/// The `MouseButton` byte of `gpui::MouseDownEvent`, as in `double_click`.
const BUTTON: usize = 0x10;
const LEFT: u8 = 2;
/// The most digits a role's id can have.
const MAX_DIGITS: usize = 20;

static NAME: OnceLock<NameFn> = OnceLock::new();
static ID: OnceLock<IdFn> = OnceLock::new();
static ABSOLUTE: OnceLock<AbsoluteFn> = OnceLock::new();
static HEADING: OnceLock<HeadingFn> = OnceLock::new();
static DIV: OnceLock<DivFn> = OnceLock::new();
static NODE: OnceLock<NodeFn> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
   /// The role whose pill the next `id` call names.
   static NEXT: Cell<Option<u64>> = const { Cell::new(None) };
   /// The role whose heading the next member list row holds.
   static HEADED: Cell<Option<u64>> = const { Cell::new(None) };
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
   install_pills(image, ix);
   install_headings(image, ix);
}

fn install_pills(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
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

fn install_headings(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("member_heading::member_heading", || {
      member_heading::member_heading(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("role click: {err}, skipping the member list");
         return;
      },
   };
   // The rows go first: a heading read with a row left unhooked would hand
   // its role to a later row.
   // SAFETY: as in `install_pills`.
   unsafe {
      let Some(div) = crate::hook_call::<DivFn>(
         image,
         found.div,
         div_detour as *const () as usize,
         "member list row div",
      ) else {
         return;
      };
      let _ = DIV.set(div);
      for &site in &found.nodes {
         // The locator checked that every site calls the same function.
         let Some(node) = crate::hook_call::<NodeFn>(
            image,
            site,
            node_detour as *const () as usize,
            "member list row node",
         ) else {
            return;
         };
         let _ = NODE.set(node);
      }
      let Some(heading) = crate::hook::<HeadingFn>(
         image,
         found.draw,
         heading_detour as *const () as usize,
         "member list heading",
      ) else {
         return;
      };
      let _ = HEADING.set(heading);
   }
   log::info!("role click: hooked the member list headings at {:#x}", found.draw);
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

/// The role a heading's id names, if it names one.
///
/// # Safety
///
/// `text` points to `len` readable bytes.
unsafe fn heading_role(text: *const u8, len: usize) -> Option<u64> {
   if text.is_null() || len == 0 || len > MAX_DIGITS {
      return None;
   }
   // SAFETY: forwarded from the caller.
   let digits = unsafe { std::slice::from_raw_parts(text, len) };
   if !digits.iter().all(u8::is_ascii_digit) {
      return None;
   }
   std::str::from_utf8(digits)
      .ok()?
      .parse()
      .ok()
      .filter(|&role| role != 0)
}

unsafe extern "C" fn heading_detour(
   text: *const u8,
   len: usize,
   title: usize,
   count: usize,
   s0: usize,
   s1: usize,
   s2: usize,
   s3: usize,
   s4: usize,
   s5: usize,
   s6: usize,
   s7: usize,
) -> usize {
   // SAFETY: the heading's id is a live string, which `heading` reads too.
   HEADED.set(on().then(|| unsafe { heading_role(text, len) }).flatten());
   // SAFETY: forwards to `heading` with its arguments.
   unsafe { HEADING.wait()(text, len, title, count, s0, s1, s2, s3, s4, s5, s6, s7) }
}

unsafe extern "C" fn div_detour(out: *mut RawAnyElement, div: *mut RawDiv) -> *mut RawAnyElement {
   if let Some(role) = HEADED.take() {
      // SAFETY: `div` is the row's own, which `into_any` is about to take.
      modal::listen_mouse_down(unsafe { &mut *div }, role as *mut u8, &PILL_VTBL);
   }
   // SAFETY: forwards to `into_any` with its arguments.
   unsafe { DIV.wait()(out, div) }
}

unsafe extern "C" fn node_detour(out: *mut RawAnyElement, node: usize) -> *mut RawAnyElement {
   // SAFETY: forwards to `into_any` with its arguments.
   let made = unsafe { NODE.wait()(out, node) };
   if let Some(role) = HEADED.take() {
      wrap_row(out, role);
   }
   made
}

/// Puts the row in `slot` in a div that listens for presses on `role`, as
/// `double_click::wrap_row` does for messages: a node takes no listener.
fn wrap_row(slot: *mut RawAnyElement, role: u64) {
   let Some(mut div) = gpui::v_stack(0.0) else {
      return;
   };
   // SAFETY: `slot` holds the row `into_any` just wrote, and gets it back or
   // the div around it.
   let mut row = unsafe { ptr::read(slot) };
   if !gpui::push_any(&mut div, &mut row) {
      // SAFETY: the row was not moved into the div.
      unsafe { ptr::write(slot, row) };
      return;
   }
   modal::listen_mouse_down(&mut div, role as *mut u8, &PILL_VTBL);
   gpui::write_any(div, slot);
}

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
/// `data` is the role's id. Headings hold no remove button, so it serves them
/// as it is.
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
