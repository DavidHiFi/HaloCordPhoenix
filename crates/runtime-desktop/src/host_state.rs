//! Answers `ui.host-state` on Windows: whether one of Discord's windows is
//! the foreground window, and whether Windows shows apps light or dark.
//! Each answer is read when asked, so nothing runs while no plugin asks.

#[link(name = "user32")]
unsafe extern "system" {
   fn GetForegroundWindow() -> isize;
   fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
   fn RegGetValueW(
      key: isize,
      subkey: *const u16,
      value: *const u16,
      flags: u32,
      kind: *mut u32,
      data: *mut core::ffi::c_void,
      size: *mut u32,
   ) -> i32;
}

/// `HKEY_CURRENT_USER`, sign-extended as Windows does.
const HKEY_CURRENT_USER: isize = 0x8000_0001_u32.cast_signed() as isize;
/// `RRF_RT_REG_DWORD`.
const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

/// The answer to `name`, or `None` for a name Windows doesn't answer here.
pub fn get(name: &str) -> Option<String> {
   match name {
      "window-focused" => Some(focused().to_string()),
      "system-theme" => Some(theme_name(apps_use_light_theme()).to_owned()),
      _ => None,
   }
}

/// Whether the foreground window is one of this process's.
fn focused() -> bool {
   let mut pid = 0u32;
   // SAFETY: plain Win32 queries; a null foreground window has no process.
   unsafe {
      let hwnd = GetForegroundWindow();
      if hwnd == 0 {
         return false;
      }
      GetWindowThreadProcessId(hwnd, &raw mut pid);
   }
   pid == std::process::id()
}

/// Windows' `AppsUseLightTheme`, or `None` where it is unset.
fn apps_use_light_theme() -> Option<u32> {
   let subkey: Vec<u16> =
      "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
   let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
   let mut data = 0u32;
   let mut size = u32::try_from(size_of::<u32>()).unwrap_or(4);
   // SAFETY: NUL-ended names, and `data` holds the DWORD the flag asks for.
   let status = unsafe {
      RegGetValueW(
         HKEY_CURRENT_USER,
         subkey.as_ptr(),
         value.as_ptr(),
         RRF_RT_REG_DWORD,
         std::ptr::null_mut(),
         (&raw mut data).cast(),
         &raw mut size,
      )
   };
   (status == 0).then_some(data)
}

/// `light` or `dark` for an `AppsUseLightTheme` value; Windows shows apps
/// light where it is unset.
fn theme_name(light: Option<u32>) -> &'static str {
   if light == Some(0) { "dark" } else { "light" }
}

#[cfg(test)]
mod tests {
   use super::{
      get,
      theme_name,
   };

   #[test]
   fn theme_follows_apps_use_light_theme() {
      assert_eq!(theme_name(Some(0)), "dark");
      assert_eq!(theme_name(Some(1)), "light");
      assert_eq!(theme_name(None), "light");
   }

   #[test]
   fn answers_known_names_only() {
      assert!(matches!(get("system-theme").as_deref(), Some("light" | "dark")));
      assert!(matches!(get("window-focused").as_deref(), Some("true" | "false")));
      assert_eq!(get("streamer-mode"), None);
      assert_eq!(get(""), None);
   }
}
