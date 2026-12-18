//! Keeps Discord's windows out of screenshots, screen recordings and screen
//! shares for the `hide-from-capture` tweak, with `SetWindowDisplayAffinity`:
//! captures show them black or not at all, while the screen shows them as
//! always.
//!
//! The affinity goes on every top-level window of this process when the first
//! hold starts and comes off when the last one ends. A window opened in
//! between keeps the default.

use std::sync::atomic::{
   AtomicBool,
   Ordering,
};

/// `WDA_EXCLUDEFROMCAPTURE`, Windows 10 2004 and later.
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;
const WDA_NONE: u32 = 0;

static ON: AtomicBool = AtomicBool::new(false);

#[link(name = "user32")]
unsafe extern "system" {
   fn EnumWindows(cb: unsafe extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
   fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
   fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
}

/// The display affinity for a hold that is `on`.
const fn affinity(on: bool) -> u32 {
   if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }
}

/// What one pass over the windows sets and counts.
struct Pass {
   pid:      u32,
   affinity: u32,
   set:      u32,
}

/// Hides this process's windows from capture while `on`, and shows them
/// again when it goes off. Only a change does anything.
pub fn enable(on: bool) {
   if ON.swap(on, Ordering::AcqRel) == on {
      return;
   }
   let set = apply(on);
   log::info!("hide from capture: {} on {set} windows", if on { "on" } else { "off" });
}

/// Sets the affinity for `on` on every top-level window of this process,
/// and returns how many took it.
fn apply(on: bool) -> u32 {
   let mut pass = Pass { pid: std::process::id(), affinity: affinity(on), set: 0 };
   // SAFETY: `set_on` uses `pass` only during this call.
   unsafe { EnumWindows(set_on, (&raw mut pass).addr().cast_signed()) };
   pass.set
}

/// Sets `lparam`'s affinity on `hwnd` when it is one of that pass's
/// process's windows.
unsafe extern "system" fn set_on(hwnd: isize, lparam: isize) -> i32 {
   // SAFETY: `lparam` is the `Pass` `apply` passed.
   let pass = unsafe { &mut *(lparam as *mut Pass) };
   let mut pid = 0u32;
   // SAFETY: Win32 calls on a window handle EnumWindows passed; Windows
   // refuses the affinity for windows of other processes on its own.
   unsafe {
      GetWindowThreadProcessId(hwnd, &raw mut pid);
      if pid == pass.pid && SetWindowDisplayAffinity(hwnd, pass.affinity) != 0 {
         pass.set += 1;
      }
   }
   1
}

#[cfg(test)]
mod tests {
   use super::{
      WDA_EXCLUDEFROMCAPTURE,
      WDA_NONE,
      affinity,
      apply,
   };

   #[link(name = "user32")]
   unsafe extern "system" {
      fn CreateWindowExW(
         ex_style: u32,
         class: *const u16,
         name: *const u16,
         style: u32,
         x: i32,
         y: i32,
         width: i32,
         height: i32,
         parent: isize,
         menu: isize,
         instance: isize,
         param: *const core::ffi::c_void,
      ) -> isize;
      fn DestroyWindow(hwnd: isize) -> i32;
      fn GetWindowDisplayAffinity(hwnd: isize, affinity: *mut u32) -> i32;
   }

   #[test]
   fn affinity_follows_the_hold() {
      assert_eq!(affinity(true), WDA_EXCLUDEFROMCAPTURE);
      assert_eq!(affinity(false), WDA_NONE);
   }

   /// A hidden window made on another thread, as Discord's are, takes the
   /// affinity from this one and gives it back.
   #[test]
   fn hides_and_shows_a_window_of_another_thread() {
      let (made, hwnd) = std::sync::mpsc::channel();
      let (done, finish) = std::sync::mpsc::channel::<()>();
      let owner = std::thread::spawn(move || {
         let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
         // SAFETY: a never-shown top-level window of a system class.
         let hwnd = unsafe {
            CreateWindowExW(
               0,
               class.as_ptr(),
               std::ptr::null(),
               0,
               0,
               0,
               64,
               64,
               0,
               0,
               0,
               std::ptr::null(),
            )
         };
         made.send(hwnd).unwrap();
         finish.recv().unwrap();
         // SAFETY: the window this thread made.
         unsafe { DestroyWindow(hwnd) };
      });
      let hwnd = hwnd.recv().unwrap();
      assert_ne!(hwnd, 0);
      let read = || {
         let mut got = u32::MAX;
         // SAFETY: a live window of this process.
         assert_ne!(unsafe { GetWindowDisplayAffinity(hwnd, &raw mut got) }, 0);
         got
      };
      assert!(apply(true) >= 1);
      assert_eq!(read(), WDA_EXCLUDEFROMCAPTURE);
      assert!(apply(false) >= 1);
      assert_eq!(read(), WDA_NONE);
      done.send(()).unwrap();
      owner.join().unwrap();
   }
}
