//! Windows' own folder picker (`IFileOpenDialog`), declared by hand like the
//! rest of Setup.

use std::{
   ffi::{
      OsString,
      c_void,
   },
   mem,
   os::windows::ffi::OsStringExt,
   path::PathBuf,
   ptr,
};

use crate::system::wide;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_FILE_OPEN_DIALOG: Guid =
   Guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7]);
const IID_FILE_OPEN_DIALOG: Guid =
   Guid(0xD57C_7288, 0xD4AD, 0x4768, [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60]);
/// Folders only, real ones, without moving the current folder.
const OPTIONS: u32 = 0x20 | 0x40 | 0x8;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

#[link(name = "ole32")]
unsafe extern "system" {
   fn CoInitializeEx(reserved: *const c_void, model: u32) -> i32;
   fn CoUninitialize();
   fn CoCreateInstance(
      class: *const Guid,
      outer: *mut c_void,
      context: u32,
      interface: *const Guid,
      object: *mut *mut c_void,
   ) -> i32;
   fn CoTaskMemFree(memory: *const c_void);
}

/// The method in `index` of a COM object's table.
///
/// # Safety
/// `object` is a live COM object and `F` matches that method's signature.
unsafe fn method<F: Copy>(object: *mut c_void, index: usize) -> F {
   // SAFETY: a COM object starts with a pointer to its method table.
   unsafe {
      let table = *object.cast::<*const *const c_void>();
      mem::transmute_copy::<*const c_void, F>(&*table.add(index))
   }
}

type Release = unsafe extern "system" fn(*mut c_void) -> u32;
type Show = unsafe extern "system" fn(*mut c_void, isize) -> i32;
type SetOptions = unsafe extern "system" fn(*mut c_void, u32) -> i32;
type SetTitle = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
type GetResult = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
type GetDisplayName = unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32;

/// Asks for a folder over `owner`. `None` when cancelled.
pub fn folder(owner: isize) -> Option<PathBuf> {
   // SAFETY: each object is checked before use and released after, and the
   // method indexes follow `IFileDialog` and `IShellItem`.
   unsafe {
      let started = CoInitializeEx(ptr::null(), 0x2 | 0x4) >= 0;
      let mut picked = None;
      let mut dialog = ptr::null_mut();
      if CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, ptr::null_mut(), 1, &IID_FILE_OPEN_DIALOG, &raw mut dialog) >= 0 {
         method::<SetOptions>(dialog, 9)(dialog, OPTIONS);
         method::<SetTitle>(dialog, 17)(dialog, wide("Where should HaloCord go?").as_ptr());
         let mut item = ptr::null_mut();
         if method::<Show>(dialog, 3)(dialog, owner) >= 0
            && method::<GetResult>(dialog, 20)(dialog, &raw mut item) >= 0
         {
            let mut name: *mut u16 = ptr::null_mut();
            if method::<GetDisplayName>(item, 5)(item, SIGDN_FILESYSPATH, &raw mut name) >= 0 {
               let length = (0..).take_while(|&at| *name.add(at) != 0).count();
               picked = Some(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(name, length))));
               CoTaskMemFree(name.cast());
            }
            method::<Release>(item, 2)(item);
         }
         method::<Release>(dialog, 2)(dialog);
      }
      if started {
         CoUninitialize();
      }
      picked
   }
}
