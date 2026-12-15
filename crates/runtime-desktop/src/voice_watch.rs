//! Watching a stream for `watch_stream` on builds without libdiscord's
//! command layer: Discord's own Watch (`watch_and_leave::watch_stream`), run
//! on its UI thread the way a Watch click runs it.

use std::sync::{
   Arc,
   OnceLock,
   atomic::{
      AtomicU8,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::voice_watch;

/// This build's watch, once located.
static WATCH: OnceLock<voice_watch::WatchStream> = OnceLock::new();

/// Finds the watch from [`crate::prepare`]. Nothing is hooked. Only on the
/// builds whose watch was checked to take the key over
/// ([`voice_watch::CHECKED_BUILDS`]): on any other, the key the loader
/// allocates could be left to no one.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let build = image.build_id.as_ref().map(ToString::to_string);
   if let Err(err) = voice_watch::checked_build(build.as_deref()) {
      log::warn!("voice watch: plugins can't watch a stream: {err}");
      return;
   }
   match crate::located::get("voice_watch::watch_stream", || voice_watch::watch_stream(ix)) {
      Ok(found) => {
         let _ = WATCH.set(found);
         log::info!("voice watch: found Discord's own watch");
      },
      Err(err) => log::warn!("voice watch: plugins can't watch a stream: {err}"),
   }
}

/// A Rust `String` as the watch takes it (`cap`, `ptr`, `len`), its bytes
/// from Discord's own allocator: the watch frees them.
#[repr(C)]
struct HostString {
   cap: usize,
   ptr: *mut u8,
   len: usize,
}

/// `watch_stream(key: String, keep_unfocused: bool, cx: &mut App)`, Rust ABI,
/// which on System V x86-64 passes the `String` by pointer and the rest as C
/// does.
type WatchFn = unsafe extern "C" fn(*mut HostString, u32, *mut std::ffi::c_void);

/// A queued watch's progress: waiting, taken by the UI thread, or given up
/// by its caller (then the UI thread skips it).
const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const GIVEN_UP: u8 = 2;

/// What the UI thread does with a queued watch: nothing once its caller gave
/// up (`None`); otherwise it asks `may` again whether the watch may still run
/// and only then runs `start` (the key allocated and the watch called).
fn take(
   progress: &AtomicU8,
   may: impl FnOnce() -> Result<(), String>,
   start: impl FnOnce() -> Result<(), String>,
) -> Option<Result<(), String>> {
   progress
      .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
      .ok()?;
   Some(may().and_then(|()| start()))
}

/// Watches stream `key` as `acting`, the account in front, through Discord's
/// own Watch on its UI thread, with the stream focused as a click does. The
/// UI thread runs it only while `acting` is still in front and `still` says
/// the watch may still run (the account still in that stream's call), both
/// asked there right before the key is made, and only if this call has not
/// given up waiting (`wait`) yet. The caller checks the key.
pub fn watch(
   acting: u64,
   key: &str,
   still: impl FnOnce() -> Result<(), String> + Send + 'static,
   wait: std::time::Duration,
) -> Result<(), String> {
   let found = *WATCH.get().ok_or("this build's stream watch was not found")?;
   if key.is_empty() {
      return Err("an empty stream key".to_owned());
   }
   if crate::gpui::alloc_or_oom_addr().is_none() {
      return Err("Discord's allocator is not known yet".to_owned());
   }
   let key = key.to_owned();
   let progress = Arc::new(AtomicU8::new(WAITING));
   let (done, ran) = std::sync::mpsc::channel::<Result<(), String>>();
   let taken = Arc::clone(&progress);
   let task = Box::new(move |app: *mut std::ffi::c_void| {
      let may = || {
         if phoenix_runtime::voice_self::front() != Some(acting) {
            return Err("another account came in front before Discord took the watch".to_owned());
         }
         still()
      };
      let start = || {
         let Some(ptr) = crate::gpui::host_alloc(key.len(), 1) else {
            return Err("Discord's allocator is not known yet".to_owned());
         };
         // SAFETY: `ptr` holds `key.len()` fresh bytes from Discord's allocator.
         unsafe { std::ptr::copy_nonoverlapping(key.as_ptr(), ptr, key.len()) };
         let mut owned = HostString {
            cap: key.len(),
            ptr,
            len: key.len(),
         };
         // SAFETY: on the UI thread inside an App update, with the live `&mut
         // App` a listener gets. The watch is the one function the locator
         // proved opens as 2.0.100825's and 2.0.101321's (three arguments:
         // the key, the flag in `esi`, the App in `rdx`), found only on those
         // two builds, where it takes the key over and frees it with
         // Discord's allocator, which made it; `owned` is not touched again.
         // The flag clear focuses the stream, as a plain Watch click does.
         unsafe {
            let watch = std::mem::transmute::<usize, WatchFn>(found.watch);
            watch(&raw mut owned, 0, app);
         }
         Ok(())
      };
      if let Some(watched) = take(&taken, may, start) {
         let _ = done.send(watched);
      }
   });
   if !crate::redraw::with_app(task) {
      return Err("Discord's window is not up yet".to_owned());
   }
   if let Ok(watched) = ran.recv_timeout(wait) {
      return watched;
   }
   if progress
      .compare_exchange(WAITING, GIVEN_UP, Ordering::AcqRel, Ordering::Acquire)
      .is_ok()
   {
      return Err("Discord's UI thread did not take the watch in time; it will not run".to_owned());
   }
   // Taken meanwhile: the UI thread is running it now, briefly.
   ran.recv_timeout(std::time::Duration::from_secs(2))
      .map_err(|_| "the watch is still running on Discord's UI thread".to_owned())?
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_watch_whose_call_changed_never_starts() {
      let started = std::cell::Cell::new(false);
      let start = || {
         started.set(true);
         Ok(())
      };
      // The account moved to another call while the watch was queued: the
      // key is never made and Discord's watch never called.
      let progress = AtomicU8::new(WAITING);
      let moved = || Err("the account is not in that stream's call".to_owned());
      assert_eq!(
         take(&progress, moved, start),
         Some(Err("the account is not in that stream's call".to_owned()))
      );
      assert!(!started.get());
      // Its caller gave up: neither is asked.
      let progress = AtomicU8::new(GIVEN_UP);
      assert_eq!(take(&progress, || panic!("asked"), || panic!("started")), None);
      // Still there: it runs, once.
      let progress = AtomicU8::new(WAITING);
      assert_eq!(take(&progress, || Ok(()), start), Some(Ok(())));
      assert!(started.get());
      assert_eq!(take(&progress, || panic!("asked"), || panic!("started")), None);
   }
}
