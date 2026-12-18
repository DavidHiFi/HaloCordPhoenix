//! Keeps Krisp from loading for the `block-krisp` tweak. Hook point found by
//! Equicord 2.
//!
//! Discord's media library starts Krisp through `krispGlobalInit(dir, log,
//! level) -> i32` and carries on without it when that fails. The library is
//! mapped after Discord starts, often before plugins run, so the choice is
//! kept in a marker file: while it is there, the library's `krispGlobalInit` is
//! made to fail as the library is mapped, before any of its code has run.
//! Turning the tweak on or off therefore takes effect at Discord's next start.

use std::{
   ffi::c_void,
   fs,
   path::{
      Path,
      PathBuf,
   },
   slice,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;

const LIBRARY: &str = "discord_media_core.dll";
const MARKER: &str = "block-krisp";
/// Only `krispGlobalInit` loads this.
const ANCHOR: &[u8] = b"krispGlobalInit: Null input argument";
/// `mov eax, 1; ret`, a failed start.
const FAIL: [u8; 6] = [0xB8, 1, 0, 0, 0, 0xC3];
const REASON_LOADED: u32 = 1;

static FILE: OnceLock<PathBuf> = OnceLock::new();
/// Whether the marker file is there.
static MARKED: AtomicBool = AtomicBool::new(false);

#[repr(C)]
struct UnicodeString {
   length:  u16,
   maximum: u16,
   buffer:  *const u16,
}

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
struct Loaded {
   flags:     u32,
   full_name: *const UnicodeString,
   base_name: *const UnicodeString,
   base:      *mut c_void,
   size:      u32,
}

type Notified = unsafe extern "system" fn(u32, *const Loaded, *mut c_void);

// Windows' own import library leaves this function out, so it is bound by name.
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
   fn LdrRegisterDllNotification(
      flags: u32,
      callback: Notified,
      context: *mut c_void,
      cookie: *mut *mut c_void,
   ) -> i32;
}

/// Watches for the media library from [`crate::prepare`] when the last session
/// asked to block Krisp.
pub fn install(home: &Path) {
   let marker = FILE.get_or_init(|| home.join(MARKER));
   if !marker.exists() {
      return;
   }
   MARKED.store(true, Ordering::Release);
   let mut cookie = std::ptr::null_mut();
   // SAFETY: the callback has the documented signature and is never removed.
   let status =
      unsafe { LdrRegisterDllNotification(0, notified, std::ptr::null_mut(), &raw mut cookie) };
   if status < 0 {
      log::warn!("krisp: no library load notices ({status:#x}), Krisp stays on");
   }
}

pub fn ready() -> bool {
   FILE.get().is_some()
}

/// Remembers whether the next start blocks Krisp.
pub fn enable(on: bool) {
   let Some(marker) = FILE.get() else {
      return;
   };
   if MARKED.swap(on, Ordering::AcqRel) == on {
      return;
   }
   let saved = if on { fs::write(marker, "") } else { fs::remove_file(marker) };
   if let Err(err) = saved {
      log::warn!("krisp: {}: {err}", marker.display());
   }
}

unsafe extern "system" fn notified(reason: u32, data: *const Loaded, _context: *mut c_void) {
   if reason != REASON_LOADED || data.is_null() {
      return;
   }
   // SAFETY: Windows passes a loaded notice, whose name outlives the call.
   let (name, base) = unsafe {
      let name = &*(*data).base_name;
      let units = usize::from(name.length) / size_of::<u16>();
      (slice::from_raw_parts(name.buffer, units), (*data).base)
   };
   if !String::from_utf16_lossy(name).eq_ignore_ascii_case(LIBRARY) {
      return;
   }
   match fail_init(base.addr()) {
      Ok(at) => log::info!("krisp: blocked @ {at:#x}"),
      Err(err) => log::warn!("krisp: {err}, Krisp stays on"),
   }
}

/// Makes `krispGlobalInit` in the library mapped at `base` fail, and returns
/// where in the library it is.
fn fail_init(base: usize) -> Result<usize, String> {
   // SAFETY: the library was just mapped, stays loaded with Discord, and none
   // of its code runs until the notice returns.
   let image = unsafe { Image::mapped(base) }.ok_or("the media library can't be read")?;
   let anchor = match image.find_data(ANCHOR)[..] {
      [anchor] => anchor,
      ref hits => return Err(format!("{} krispGlobalInit messages", hits.len())),
   };
   let mut inits = image
      .rip_refs(anchor..anchor + 1)
      .into_iter()
      .filter_map(|(field, _)| image.function_containing(field))
      .collect::<Vec<usize>>();
   inits.sort_unstable();
   inits.dedup();
   let [init] = inits[..] else {
      return Err(format!("{} krispGlobalInit functions", inits.len()));
   };
   // SAFETY: nothing runs or reads the function yet, and it is longer than
   // the six bytes.
   unsafe { image.write_code(init, &FAIL) }.map_err(|err| err.to_string())?;
   Ok(init - base)
}
