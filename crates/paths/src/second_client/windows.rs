//! Match the full native image path, never a caption or account name.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::Path};
use windows_sys::Win32::{
   Foundation::{CloseHandle, HWND, LPARAM},
   System::Threading::{
      OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
   },
   UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
};

struct Search<'a> {
   image: &'a Path,
   found: bool,
}

unsafe extern "system" fn inspect(window: HWND, context: LPARAM) -> i32 {
   // SAFETY: Enumeration is synchronous and the caller owns Search throughout.
   let search = unsafe { &mut *(context as *mut Search<'_>) };
   let mut owner = 0;
   // SAFETY: The OS supplies this HWND. Both calls tolerate closed windows.
   unsafe {
      if IsWindowVisible(window) == 0 || GetWindowThreadProcessId(window, &raw mut owner) == 0 {
         return 1;
      }
   }
   // SAFETY: Query-only access, never a process write or a window activation.
   let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner) };
   if process.is_null() {
      return 1;
   }
   let mut buffer = [0_u16; 1024];
   let mut len = 1024;
   // SAFETY: len starts at the buffer's capacity. Always release our own handle.
   let read = unsafe {
      let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len);
      CloseHandle(process);
      ok != 0
   };
   if read
      && OsString::from_wide(&buffer[..len as usize]).eq_ignore_ascii_case(search.image.as_os_str())
   {
      search.found = true;
      return 0;
   }
   1
}

pub(super) fn running(image: &Path) -> super::Result<bool> {
   let mut search = Search {
      image,
      found: false,
   };
   // SAFETY: EnumWindows calls inspect with the unique pointer to our stack value.
   let complete = unsafe { EnumWindows(Some(inspect), (&raw mut search) as LPARAM) };
   if complete == 0 && !search.found {
      return Err(super::START);
   }
   Ok(search.found)
}
