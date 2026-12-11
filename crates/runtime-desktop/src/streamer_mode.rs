//! The `streamer-mode` tweak: Streamer Mode is on while any plugin holds it,
//! and goes back off when the last hold is let go, if the hold turned it on.
//!
//! Streamer Mode is a local GPUI global of the desktop app, changed only
//! through its app-level setter on the UI thread with the live `App`
//! (`phoenix_sigs::locate::streamer_mode`). Everything here runs in
//! [`flush_pending`], which the workspace overlay detour calls on each frame
//! Discord draws, with that frame's `App`: a hold or let-go asked for from a
//! plugin's thread waits for the next frame (at once while Discord's window is
//! open, otherwise as soon as it opens). The setter is called as Auto Streamer
//! Mode calls it (`automatic = true`), so it shows the same notice and saves
//! the setting the same way.
//!
//! Ownership: the hold owns Streamer Mode only when it turned it on. While it
//! owns it, each frame reads it back; once the user turns it off, the hold owns
//! it no more and never turns it off (or on) again by itself, so a user's own
//! change always wins. Ownership is also kept in a marker file in Sunbird's
//! home, since the setter saves the setting: if Discord ends while a hold owns
//! Streamer Mode, the next start turns it back off at its first frame unless a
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

static FOUND: OnceLock<(SetFn, GetFn)> = OnceLock::new();
static MARKER: OnceLock<PathBuf> = OnceLock::new();
/// A hold or let-go, or a marker from the last run, waits for a frame.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The hold owns Streamer Mode: each frame reads it back.
static WATCH: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
   held:    false,
   applied: false,
   owned:   false,
});

struct State {
   /// Whether a plugin holds the tweak now.
   held:    bool,
   /// Whether the current hold has been applied at a frame.
   applied: bool,
   /// Whether a hold turned Streamer Mode on and the user hasn't turned it
   /// off since (also from the last run, through the marker).
   owned:   bool,
}

const MARKER_NAME: &str = "streamer-mode.owned";

/// Finds the setter and getter from [`crate::prepare`], after the workspace
/// overlay detour (the only place they run) is installed.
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
         // SAFETY: the locator checked both are the setter and getter (in the
         // mapped image), with these System V signatures on x86-64 Linux.
         let pair = unsafe {
            (
               std::mem::transmute::<usize, SetFn>(found.set),
               std::mem::transmute::<usize, GetFn>(found.get),
            )
         };
         let marker = home.join(MARKER_NAME);
         if marker.exists() {
            // The last run ended while a hold owned Streamer Mode.
            STATE.lock().unwrap_or_else(PoisonError::into_inner).owned = true;
            PENDING.store(true, Ordering::Release);
            log::info!("streamer mode: a hold owned it when Discord last ended; checking at the first frame");
         }
         let _ = MARKER.set(marker);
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
   if !on {
      state.applied = false;
   }
   drop(state);
   PENDING.store(true, Ordering::Release);
   crate::accessories::invalidate_discord_windows();
}

fn set_owned(state: &mut State, owned: bool) {
   state.owned = owned;
   WATCH.store(owned, Ordering::Release);
   if let Some(marker) = MARKER.get() {
      let done = if owned {
         std::fs::write(marker, b"1\n")
      } else {
         std::fs::remove_file(marker).or_else(|err| {
            if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
         })
      };
      if let Err(err) = done {
         log::warn!("streamer mode: {}: {err}", marker.display());
      }
   }
}

/// Applies a pending hold or let-go, and watches an owned Streamer Mode, with
/// the live `App`.
///
/// # Safety
///
/// On GPUI's UI thread during a workspace render, with `app` null or that
/// render's live `&mut gpui::App`.
pub unsafe fn flush_pending(app: *mut c_void) {
   if app.is_null() || !(PENDING.load(Ordering::Acquire) || WATCH.load(Ordering::Acquire)) {
      return;
   }
   let Some(&(set, get)) = FOUND.get() else {
      return;
   };
   let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   PENDING.store(false, Ordering::Release);
   // SAFETY: the caller passes the live App on its UI thread.
   let on = unsafe { get(app) } & 0xff != 0;
   if state.owned && !on {
      // The user turned it off: a hold never touches it again on its own.
      set_owned(&mut state, false);
      log::info!("streamer mode: turned off by hand; the hold lets it be");
   }
   if state.held && !state.applied {
      state.applied = true;
      if !on {
         // SAFETY: as above; Auto Streamer Mode calls it the same way.
         unsafe { set(1, 1, app) };
         set_owned(&mut state, true);
         log::info!("streamer mode: on while a plugin holds it");
      }
   } else if !state.held && state.owned {
      // SAFETY: as above.
      unsafe { set(0, 1, app) };
      set_owned(&mut state, false);
      log::info!("streamer mode: back off");
   }
   if !state.owned {
      WATCH.store(false, Ordering::Release);
   }
}
