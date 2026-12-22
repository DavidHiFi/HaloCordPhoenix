//! The taskbar button's icon and name.
//!
//! The taskbar draws a window's button from its app, which it finds through
//! the AppUserModel ID: Discord Development's shortcut or executable, so the
//! black Discord icon showed even with HaloCord's on the window. Giving the
//! window an ID of its own with relaunch properties makes the taskbar take
//! HaloCord's icon, name and launcher instead. Discord's icon choice clears
//! them, and the window goes back to Discord's app.

use std::{
   ffi::c_void,
   path::Path,
   ptr,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

#[repr(C)]
struct PropertyKey {
   fmtid: Guid,
   pid:   u32,
}

/// A `PROPVARIANT` holding nothing or a borrowed wide string.
#[repr(C)]
struct PropVariant {
   vt:       u16,
   reserved: [u16; 3],
   value:    *const u16,
   _pad:     usize,
}

#[repr(C)]
struct PropertyStoreVtbl {
   query_interface: usize,
   add_ref:         usize,
   release:         unsafe extern "system" fn(*mut c_void) -> u32,
   get_count:       usize,
   get_at:          usize,
   get_value:
      unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32,
   set_value:
      unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32,
   commit:          unsafe extern "system" fn(*mut c_void) -> i32,
}

#[link(name = "shell32")]
unsafe extern "system" {
   fn SHGetPropertyStoreForWindow(hwnd: isize, riid: *const Guid, out: *mut *mut c_void) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
   fn PropVariantClear(value: *mut PropVariant) -> i32;
}

const IID_IPROPERTY_STORE: Guid = Guid(
   0x886D_8EEB,
   0x8CF2,
   0x4446,
   [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
);
/// `PKEY_AppUserModel_*`'s format id.
const APP_USER_MODEL: Guid = Guid(
   0x9F4C_2855,
   0x9F79,
   0x4B39,
   [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
);
const RELAUNCH_COMMAND: u32 = 2;
const RELAUNCH_ICON: u32 = 3;
const RELAUNCH_NAME: u32 = 4;
const ID: u32 = 5;
const VT_EMPTY: u16 = 0;
const VT_LPWSTR: u16 = 31;

/// HaloCord's own app on the taskbar, apart from Discord Development's.
pub const APP_ID: &str = "HaloCord.Sunbird";
const NAME: &str = "HaloCord";

/// What the window's AppUserModel properties are set to, in the order they
/// are written: the ID goes last, so the taskbar reads the rest with it.
fn properties(icon: &Path, launcher: &Path) -> [(u32, String); 4] {
   [
      (RELAUNCH_COMMAND, format!("\"{}\"", launcher.display())),
      (RELAUNCH_NAME, NAME.to_owned()),
      (RELAUNCH_ICON, format!("{},0", icon.display())),
      (ID, APP_ID.to_owned()),
   ]
}

/// Gives `hwnd`'s taskbar button `icon` under HaloCord's name, or with
/// `None` hands the button back to Discord's app.
pub fn mark(hwnd: isize, icon: Option<&Path>) {
   let mut raw = ptr::null_mut();
   let iid = IID_IPROPERTY_STORE;
   // SAFETY: a window of this process and an out pointer to a local.
   let found = unsafe { SHGetPropertyStoreForWindow(hwnd, &raw const iid, &raw mut raw) };
   if found < 0 || raw.is_null() {
      log::warn!("window: no taskbar properties for {hwnd:#x}: {found:#x}");
      return;
   }
   // SAFETY: a live `IPropertyStore`, its vtable first.
   let vtbl = unsafe { &**raw.cast::<*const PropertyStoreVtbl>() };
   let launcher = phoenix_ui_desktop::launcher().or_else(|| std::env::current_exe().ok());
   let wanted = icon.zip(launcher.as_deref()).map(|(icon, launcher)| properties(icon, launcher));
   let clear = [RELAUNCH_COMMAND, RELAUNCH_NAME, RELAUNCH_ICON, ID].map(|pid| (pid, None));
   let entries: Vec<(u32, Option<Vec<u16>>)> = match &wanted {
      Some(set) => set.iter().map(|(pid, text)| (*pid, Some(super::wide(text)))).collect(),
      // The ID clears first, so the button leaves HaloCord's app at once.
      None => clear.into_iter().rev().collect(),
   };
   let mut failed = 0;
   for (pid, text) in &entries {
      let key = PropertyKey {
         fmtid: APP_USER_MODEL,
         pid:   *pid,
      };
      let value = PropVariant {
         vt:       if text.is_some() { VT_LPWSTR } else { VT_EMPTY },
         reserved: [0; 3],
         value:    text.as_ref().map_or(ptr::null(), |text| text.as_ptr()),
         _pad:     0,
      };
      // SAFETY: a live store, and a key and value it copies during the call.
      if unsafe { (vtbl.set_value)(raw, &raw const key, &raw const value) } < 0 {
         failed += 1;
      }
   }
   // SAFETY: the store this function got, released once.
   unsafe {
      (vtbl.commit)(raw);
      (vtbl.release)(raw);
   }
   if failed > 0 {
      log::warn!("window: {failed} taskbar properties did not take on {hwnd:#x}");
   }
}

/// Puts HaloCord's app ID on a shortcut's property store. True when it was
/// not there yet; the caller saves the shortcut.
///
/// # Safety
///
/// `store` is a live `IPropertyStore`.
pub unsafe fn claim(store: *mut c_void) -> Result<bool, String> {
   // SAFETY: a live `IPropertyStore`, its vtable first.
   let vtbl = unsafe { &**store.cast::<*const PropertyStoreVtbl>() };
   let key = PropertyKey {
      fmtid: APP_USER_MODEL,
      pid:   ID,
   };
   let id = super::wide(APP_ID);
   let mut now = PropVariant {
      vt:       VT_EMPTY,
      reserved: [0; 3],
      value:    ptr::null(),
      _pad:     0,
   };
   // SAFETY: a live store, a key and an empty value to fill. A string value is
   // NUL-terminated, and the comparison stops at the first difference.
   let same = unsafe {
      let found = (vtbl.get_value)(store, &raw const key, &raw mut now);
      let same = found >= 0
         && now.vt == VT_LPWSTR
         && !now.value.is_null()
         && id.iter().enumerate().all(|(at, unit)| *now.value.add(at) == *unit);
      PropVariantClear(&raw mut now);
      same
   };
   if same {
      return Ok(false);
   }
   let value = PropVariant {
      vt:       VT_LPWSTR,
      reserved: [0; 3],
      value:    id.as_ptr(),
      _pad:     0,
   };
   // SAFETY: a live store, and a key and value it copies during the call.
   let result = unsafe {
      match (vtbl.set_value)(store, &raw const key, &raw const value) {
         set if set < 0 => set,
         _ => (vtbl.commit)(store),
      }
   };
   if result < 0 {
      return Err(format!("the app ID did not take ({result:#x})"));
   }
   Ok(true)
}

#[cfg(test)]
mod tests {
   use std::path::Path;

   use super::{
      APP_ID,
      ID,
      RELAUNCH_COMMAND,
      RELAUNCH_ICON,
      RELAUNCH_NAME,
      properties,
   };

   #[test]
   fn the_taskbar_gets_halocords_icon_name_and_launcher_with_the_id_last() {
      let set = properties(
         Path::new(r"C:\Users\me\AppData\Local\Sunbird\halocord.ico"),
         Path::new(r"C:\Program Files\Sunbird\sunbird.exe"),
      );
      assert_eq!(set[0], (RELAUNCH_COMMAND, r#""C:\Program Files\Sunbird\sunbird.exe""#.to_owned()));
      assert_eq!(set[1], (RELAUNCH_NAME, "HaloCord".to_owned()));
      assert_eq!(set[2], (RELAUNCH_ICON, r"C:\Users\me\AppData\Local\Sunbird\halocord.ico,0".to_owned()));
      assert_eq!(set[3], (ID, APP_ID.to_owned()));
   }
}
