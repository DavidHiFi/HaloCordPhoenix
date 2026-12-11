//! The `streamer-mode` tweak: Streamer Mode is on while any plugin holds it,
//! and goes back off when the last hold is let go, unless the user changed it
//! in the meantime.
//!
//! Streamer Mode is a local GPUI global of the desktop app, changed only
//! through its app-level setter on the UI thread with the live `App`
//! (`phoenix_sigs::locate::streamer_mode`). Everything here runs in
//! [`flush_pending`], which the workspace overlay detour calls on each frame
//! Discord draws, with that frame's `App`: a hold or let-go asked for from a
//! plugin's thread waits for the next frame (at once while Discord's window is
//! open, otherwise as soon as it opens).
//!
//! Ownership is Phoenix's own: a hold turns Streamer Mode on the way Auto
//! Streamer Mode does, `*auto(cx) = 1` then `set(true, true, cx)`. Any manual
//! change (the settings switch, the Toggle Streamer Mode key) clears that flag
//! inside the setter, so at let-go the flag still set means nobody touched it
//! since, and only then is it turned back off. A user's own change always wins.
//! A marker file in Sunbird's home, written before Streamer Mode is turned on,
//! carries the hold over a restart (the setter saves the setting, the flag is
//! not saved): the next start turns it back off at its first frame unless a
//! plugin holds it again by then.

use std::{
   ffi::c_void,
   path::{
      Path,
      PathBuf,
   },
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
/// `auto(cx: &mut App) -> &mut bool`.
type AutoFn = unsafe extern "C" fn(*mut c_void) -> *mut u8;

#[derive(Clone, Copy)]
struct Fns {
   set:  SetFn,
   get:  GetFn,
   auto: AutoFn,
}

static FOUND: OnceLock<Fns> = OnceLock::new();
static MARKER: OnceLock<PathBuf> = OnceLock::new();
/// A hold, a let-go or a marker from the last run waits for a frame.
static PENDING: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
   held:     false,
   applied:  false,
   owned:    false,
   restored: false,
});

struct State {
   /// Whether a plugin holds the tweak now.
   held:     bool,
   /// Whether the current hold has been applied at a frame.
   applied:  bool,
   /// Whether a hold turned Streamer Mode on (the marker file exists).
   owned:    bool,
   /// Whether `owned` came from the last run's marker and no frame has
   /// handled it yet (the automatic flag isn't saved across a restart).
   restored: bool,
}

const MARKER_NAME: &str = "streamer-mode.owned";

/// Finds the functions from [`crate::prepare`], after the workspace overlay
/// detour (the only place they run) is installed.
pub fn install(ix: &crate::located::LazyIndex<'_>, home: &Path) {
   if !crate::modal::hooked() {
      log::warn!("streamer mode: the workspace overlay is not hooked, the streamer-mode tweak is off");
      return;
   }
   let found = crate::located::get("streamer_mode::streamer_mode", || {
      phoenix_sigs::locate::streamer_mode::streamer_mode(ix)
   });
   match found {
      Ok(found) => {
         // SAFETY: the locator checked these are the setter, getter and flag
         // accessor (in the mapped image), with these System V signatures on
         // x86-64 Linux.
         let fns = unsafe {
            Fns {
               set:  std::mem::transmute::<usize, SetFn>(found.set),
               get:  std::mem::transmute::<usize, GetFn>(found.get),
               auto: std::mem::transmute::<usize, AutoFn>(found.auto),
            }
         };
         let marker = home.join(MARKER_NAME);
         if marker.exists() {
            let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
            state.owned = true;
            state.restored = true;
            PENDING.store(true, Ordering::Release);
            log::info!("streamer mode: a hold had it on when Discord last ended; checking at the first frame");
         }
         let _ = MARKER.set(marker);
         let _ = FOUND.set(fns);
         log::info!(
            "streamer mode: set {:#x}, get {:#x}, auto {:#x}",
            found.set,
            found.get,
            found.auto
         );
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
   if !on {
      state.applied = false;
   }
   drop(state);
   PENDING.store(true, Ordering::Release);
   crate::accessories::invalidate_discord_windows();
}

/// Writes (`true`) or removes the marker; whether that worked.
fn mark(owned: bool) -> bool {
   let Some(marker) = MARKER.get() else {
      return false;
   };
   let done = if owned {
      std::fs::write(marker, b"1\n")
   } else {
      std::fs::remove_file(marker).or_else(|err| {
         if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
      })
   };
   if let Err(err) = &done {
      log::warn!("streamer mode: {}: {err}", marker.display());
   }
   done.is_ok()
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
   let Some(fns) = FOUND.get().copied() else {
      return;
   };
   let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   PENDING.store(false, Ordering::Release);
   // SAFETY: the caller passes the live App on its UI thread; `auto` returns a
   // pointer into it, valid for this frame.
   let (on, auto) = unsafe { ((fns.get)(app) & 0xff != 0, (fns.auto)(app)) };
   if auto.is_null() {
      return;
   }
   if state.held && !state.applied {
      state.applied = true;
      if !on {
         // The marker first: a hold that can't be remembered never turns it on.
         if mark(true) {
            // SAFETY: as above; Auto Streamer Mode turns it on the same way.
            unsafe {
               auto.write(1);
               (fns.set)(1, 1, app);
            }
            state.owned = true;
            log::info!("streamer mode: on while a plugin holds it");
         }
      } else if state.restored {
         // Still on from the last run's hold, and held again: ours again.
         // SAFETY: as above.
         unsafe { auto.write(1) };
      }
      state.restored = false;
   } else if !state.held && state.owned {
      // Ours only if nobody changed it since: no manual change cleared the
      // flag (or, after a restart, the flag couldn't be kept).
      // SAFETY: as above.
      let untouched = state.restored || unsafe { auto.read() } != 0;
      if on && untouched {
         // SAFETY: as above.
         unsafe { (fns.set)(0, 1, app) };
         log::info!("streamer mode: back off");
      } else if on {
         log::info!("streamer mode: changed by hand while held; left on");
      }
      state.owned = false;
      state.restored = false;
      mark(false);
   }
}
