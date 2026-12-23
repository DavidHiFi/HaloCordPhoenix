//! Windows checks made only when someone requests another window.
use std::ptr::null_mut;

use windows_sys::{
   Win32::{
      Foundation::{
         ERROR_FILE_NOT_FOUND,
         ERROR_PATH_NOT_FOUND,
         HWND,
         LPARAM,
      },
      System::Registry::{
         HKEY_CURRENT_USER,
         HKEY_LOCAL_MACHINE,
         RRF_RT_ANY,
         RRF_SUBKEY_WOW6432KEY,
         RRF_SUBKEY_WOW6464KEY,
         RegGetValueW,
      },
      UI::WindowsAndMessaging::{
         EnumWindows,
         GetWindowTextW,
         GetWindowThreadProcessId,
         IsWindowVisible,
      },
   },
   core::w,
};

/// `UserDataDir` policy overrides Chromium's argument. Query existence only.
/// If policy access is denied we cannot guarantee a separate profile.
pub(super) fn separate_profile_allowed(browser: &str) -> bool {
   let vendor = match browser {
      "chrome" => r"Google\Chrome",
      "edge" => r"Microsoft\Edge",
      "brave" => r"BraveSoftware\Brave",
      "helium" => "Helium",
      _ => return false,
   };
   for product in [vendor, "Chromium"] {
      let key: Vec<u16> = format!("SOFTWARE\\Policies\\{product}\0")
         .encode_utf16()
         .collect();
      for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
         for view in [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY] {
            // SAFETY: both strings are terminated and no output buffer is
            // passed.
            let code = unsafe {
               RegGetValueW(
                  hive,
                  key.as_ptr(),
                  w!("UserDataDir"),
                  RRF_RT_ANY | view,
                  null_mut(),
                  null_mut(),
                  null_mut(),
               )
            };
            if !matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
               return false;
            }
         }
      }
   }
   true
}

struct Windows {
   pid:     u32,
   other:   bool,
   discord: bool,
}

unsafe extern "system" fn inspect(window: HWND, context: LPARAM) -> i32 {
   // SAFETY: EnumWindows calls this synchronously while the caller owns the
   // context.
   let state = unsafe { &mut *(context as *mut Windows) };
   let mut owner = 0;
   // SAFETY: the OS supplies the window handle. The output is a writable DWORD.
   unsafe { GetWindowThreadProcessId(window, &raw mut owner) };
   // SAFETY: IsWindowVisible accepts handles that have just closed.
   if owner == state.pid && unsafe { IsWindowVisible(window) } != 0 {
      let mut caption = [0_u16; 512];
      // SAFETY: the buffer is writable for the supplied length including its
      // terminator.
      let n = unsafe { GetWindowTextW(window, caption.as_mut_ptr(), 512) };
      if n > 0 {
         let title = String::from_utf16_lossy(&caption);
         if title.to_ascii_lowercase().contains("discord") {
            state.discord = true;
            return 0;
         }
         state.other = true;
      }
   }
   1
}

// A link opened in a normal browser window may keep the profile running
// after its app window was closed. Hand a new app window to the same profile.
pub(super) fn only_other_windows(pid: u32) -> bool {
   let mut state = Windows {
      pid,
      other: false,
      discord: false,
   };
   // SAFETY: the callback receives a unique pointer valid throughout this
   // synchronous call.
   let complete = unsafe { EnumWindows(Some(inspect), (&raw mut state) as LPARAM) };
   complete != 0 && state.other && !state.discord
}
