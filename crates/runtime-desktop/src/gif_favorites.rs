//! Opens the GIF picker on the Favorites category for the
//! `gif-favorites-first` tweak
//! ([`phoenix_sigs::locate::gif_picker::favorites_first`]). Hook point found by
//! Equicord 2.
//!
//! The picker's constructor fetches the favorites while its view is still the
//! category list, then moves the finished picker to its entity. That one call
//! goes to [`load_detour`], which stores the view a click on Favorites would
//! have stored, so the picker opens there and its back arrow still leads to the
//! categories.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::gif_picker::{
   FAVORITES_VIEW,
   favorites_first,
};

/// `load_favorites(picker, query, track, cx)`.
type LoadFn = unsafe extern "C" fn(*mut u8, usize, u8, usize);

static LOAD: OnceLock<LoadFn> = OnceLock::new();
static VIEW: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("gif_picker::favorites_first", || favorites_first(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("gif favorites first: {err}");
         return;
      },
   };
   VIEW.store(found.view, Ordering::Release);
   let detour = load_detour as *const () as usize;
   // SAFETY: runs before Discord's threads, and the detour keeps the call's
   // ABI.
   let load = unsafe { crate::hook_call::<LoadFn>(image, found.site, detour, "gif favorites first") };
   if let Some(load) = load {
      let _ = LOAD.set(load);
      log::info!("gif favorites first: hooked @ {:#x}", found.site);
   }
}

pub fn ready() -> bool {
   LOAD.get().is_some()
}

pub fn enable(on: bool) {
   ON.store(on, Ordering::Release);
}

unsafe extern "C" fn load_detour(picker: *mut u8, query: usize, track: u8, cx: usize) {
   if ON.load(Ordering::Acquire) && !picker.is_null() {
      // SAFETY: the constructor passes its own unfinished picker, which holds
      // its view at this offset, and nothing else reaches it yet.
      unsafe {
         picker
            .add(VIEW.load(Ordering::Acquire))
            .cast::<u16>()
            .write_unaligned(FAVORITES_VIEW);
      }
   }
   // SAFETY: the call's own arguments.
   unsafe { LOAD.wait()(picker, query, track, cx) }
}
