//! The `streamer-mode` tweak: Streamer Mode is on while any plugin holds it,
//! and goes back to what it was when the last hold is let go.
//!
//! Streamer Mode is a local GPUI global of the desktop app, changed only
//! through its app-level setter on the UI thread with the live `App`
//! (`phoenix_sigs::locate::streamer_mode`). A change asked for from a plugin's
//! thread waits for the next frame Discord draws, where the workspace overlay
//! detour hands it the `App` ([`flush_pending`]): at once while Discord's
//! window is open, otherwise as soon as it opens. The setter is called as Auto
//! Streamer Mode calls it (`automatic = true`), so it shows the same notice and
//! saves the setting the same way. On let-go, Streamer Mode is turned off only
//! if the hold turned it on and it is still on; a change the user made in the
//! meantime is left alone.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

/// `set(enabled, automatic, cx: &mut App)`, System V.
type SetFn = unsafe extern "C" fn(u32, u32, *mut c_void);
/// `get(cx: &App) -> bool`, the bool in `al`.
type GetFn = unsafe extern "C" fn(*mut c_void) -> u32;

static FOUND: OnceLock<(SetFn, GetFn)> = OnceLock::new();
static PENDING: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
   held:    false,
   applied: false,
   turned:  false,
});

struct State {
   /// Whether a plugin holds the tweak now.
   held:    bool,
   /// Whether the hold has been applied (Streamer Mode checked and, if it was
   /// off, turned on).
   applied: bool,
   /// Whether applying it turned Streamer Mode on (it was off before).
   turned:  bool,
}

/// Finds the setter and getter from [`crate::prepare`].
pub fn install(ix: &crate::located::LazyIndex<'_>) {
   let found = crate::located::get("streamer_mode::streamer_mode", || {
      phoenix_sigs::locate::streamer_mode::streamer_mode(ix)
   });
   match found {
      Ok(found) => {
         // SAFETY: the locator checked both are the setter and getter (in the
         // mapped image), with these System V signatures on x86-64 Linux.
         let pair = unsafe {
            (
               std::mem::transmute::<usize, SetFn>(found.set),
               std::mem::transmute::<usize, GetFn>(found.get),
            )
         };
         let _ = FOUND.set(pair);
         log::info!("streamer mode: set {:#x}, get {:#x}", found.set, found.get);
      },
      Err(err) => log::warn!("streamer mode: {err}, the streamer-mode tweak is off"),
   }
}

/// Whether this build can hold Streamer Mode on.
pub fn ready() -> bool {
   FOUND.get().is_some()
}

/// Whether any plugin holds the tweak, from [`crate::holds`].
pub fn hold(on: bool) {
   let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   if state.held == on {
      return;
   }
   state.held = on;
   drop(state);
   PENDING.store(true, Ordering::Release);
   crate::accessories::invalidate_discord_windows();
}

/// Applies a pending hold or let-go with the live `App`.
///
/// # Safety
///
/// On GPUI's UI thread during a workspace render, with `app` null or that
/// render's live `&mut gpui::App`.
pub unsafe fn flush_pending(app: *mut c_void) {
   if app.is_null() || !PENDING.load(Ordering::Acquire) {
      return;
   }
   let Some(&(set, get)) = FOUND.get() else {
      return;
   };
   if !PENDING.swap(false, Ordering::AcqRel) {
      return;
   }
   let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   // SAFETY: the caller passes the live App on its UI thread.
   let on = unsafe { get(app) } & 0xff != 0;
   if state.held && !state.applied {
      state.applied = true;
      state.turned = !on;
      if !on {
         // SAFETY: as above; Auto Streamer Mode calls it the same way.
         unsafe { set(1, 1, app) };
         log::info!("streamer mode: on while a plugin holds it");
      }
   } else if !state.held && state.applied {
      state.applied = false;
      if state.turned && on {
         // SAFETY: as above.
         unsafe { set(0, 1, app) };
         log::info!("streamer mode: back off");
      }
      state.turned = false;
   }
}
