//! Match the full native image path, never a caption or account name.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::Path};
use windows_sys::Win32::{
   Foundation::{
      CloseHandle, ERROR_NO_MORE_FILES, GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM,
   },
   System::Diagnostics::ToolHelp::{
      CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
      TH32CS_SNAPPROCESS,
   },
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
   if matches_image(owner, search.image) {
      search.found = true;
      return 0;
   }
   1
}

fn matches_image(owner: u32, image: &Path) -> bool {
   // SAFETY: Query-only access, never a process write or a window activation.
   let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner) };
   if process.is_null() {
      return false;
   }
   let mut buffer = [0_u16; 1024];
   let mut len = 1024;
   // SAFETY: len starts at the buffer's capacity. Always release our own handle.
   let read = unsafe {
      let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len);
      CloseHandle(process);
      ok != 0
   };
   read && OsString::from_wide(&buffer[..len as usize]).eq_ignore_ascii_case(image.as_os_str())
}

/// A hidden client, a launcher waiting for exit or a process still starting
/// owns its profile even before there is an HWND.
pub(super) fn in_use(image: &Path) -> super::Result<bool> {
   let name = image.file_name().ok_or(super::PROFILE)?;
   let mut entry = PROCESSENTRY32W {
      dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(|_| super::START)?,
      ..Default::default()
   };
   // SAFETY: This snapshot contains process metadata only.
   let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
   if snapshot == INVALID_HANDLE_VALUE {
      return Err(super::START);
   }
   // SAFETY: The snapshot is valid and the struct carries its ABI size.
   let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) };
   let result = loop {
      if more == 0 {
         // SAFETY: Immediately read the last enumeration result on this thread.
         break if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
            Ok(false)
         } else {
            Err(super::START)
         };
      }
      let end = entry
         .szExeFile
         .iter()
         .position(|c| *c == 0)
         .unwrap_or(entry.szExeFile.len());
      if OsString::from_wide(&entry.szExeFile[..end]).eq_ignore_ascii_case(name)
         && matches_image(entry.th32ProcessID, image)
      {
         break Ok(true);
      }
      // SAFETY: Same snapshot and entry, still live.
      more = unsafe { Process32NextW(snapshot, &raw mut entry) };
   };
   // SAFETY: Release our snapshot exactly once.
   unsafe { CloseHandle(snapshot) };
   result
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
