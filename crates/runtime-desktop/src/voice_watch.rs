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

use phoenix_sigs::locate::voice_watch;

/// This build's watch, once located.
static WATCH: OnceLock<voice_watch::WatchStream> = OnceLock::new();

/// Finds the watch from [`crate::prepare`]. Nothing is hooked.
pub fn install(ix: &crate::located::LazyIndex<'_>) {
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

/// Watches stream `key` as `acting`, the account in front, through Discord's
/// own Watch on its UI thread, with the stream focused as a click does. The
/// UI thread runs it only while `acting` is still in front, and only if this
/// call has not given up waiting (`wait`) yet. The caller checks the key and
/// that the account is in that call.
pub fn watch(acting: u64, key: &str, wait: std::time::Duration) -> Result<(), String> {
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
      if taken
         .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
         .is_err()
      {
         return;
      }
      if phoenix_runtime::voice_self::front() != Some(acting) {
         let _ = done.send(Err("another account came in front before Discord took the watch".to_owned()));
         return;
      }
      let Some(ptr) = crate::gpui::host_alloc(key.len(), 1) else {
         let _ = done.send(Err("Discord's allocator is not known yet".to_owned()));
         return;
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
      // proved opens as 2.0.100825's and 2.0.101321's (three arguments: the
      // key, the flag in `esi`, the App in `rdx`). It takes the key over and
      // frees it with Discord's allocator, which made it; `owned` is not
      // touched again. The flag clear focuses the stream, as a plain Watch
      // click does.
      unsafe {
         let watch = std::mem::transmute::<usize, WatchFn>(found.watch);
         watch(&raw mut owned, 0, app);
      }
      let _ = done.send(Ok(()));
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
