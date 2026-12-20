//! Identify the native client and its runtime by their full paths.
use std::{
   ffi::OsString,
   os::windows::ffi::OsStringExt,
   path::{
      Component,
      Path,
      Prefix,
   },
};

use windows_sys::Win32::{
   Foundation::{
      CloseHandle,
      ERROR_NO_MORE_FILES,
      GetLastError,
      HANDLE,
      HWND,
      INVALID_HANDLE_VALUE,
      LPARAM,
   },
   System::{
      Diagnostics::ToolHelp::{
         CreateToolhelp32Snapshot,
         MODULEENTRY32W,
         Module32FirstW,
         Module32NextW,
         PROCESSENTRY32W,
         Process32FirstW,
         Process32NextW,
         TH32CS_SNAPMODULE,
         TH32CS_SNAPMODULE32,
         TH32CS_SNAPPROCESS,
      },
      Threading::{
         OpenProcess,
         PROCESS_QUERY_LIMITED_INFORMATION,
         QueryFullProcessImageNameW,
      },
   },
   UI::WindowsAndMessaging::{
      EnumWindows,
      GetClassNameW,
      GetWindowThreadProcessId,
      IsWindowVisible,
      SW_SHOWNA,
      ShowWindowAsync,
   },
};

struct Search<'a> {
   image:            &'a Path,
   expected_runtime: Option<&'a Path>,
   visible:          bool,
   hidden:           HWND,
}

unsafe extern "system" fn inspect(window: HWND, context: LPARAM) -> i32 {
   // SAFETY: Enumeration is synchronous and the caller owns Search throughout.
   let search = unsafe { &mut *(context as *mut Search<'_>) };
   let mut owner = 0;
   let mut class = [0_u16; 64];
   // SAFETY: The OS supplied the handle and the buffer has 64 units.
   let len = unsafe { GetClassNameW(window, class.as_mut_ptr(), 64) };
   // Match the same class as runtime-desktop's native window integration.
   if len != 11 || !class[..11].iter().copied().eq("Zed::Window".encode_utf16()) {
      return 1;
   }
   // SAFETY: The OS supplied the handle. This query does not activate it.
   if search.expected_runtime.is_some() && unsafe { IsWindowVisible(window) } == 0 {
      return 1;
   }
   // SAFETY: The query tolerates a window closing during enumeration.
   if unsafe { GetWindowThreadProcessId(window, &raw mut owner) } != 0
      && matches_process(owner, search.image, search.expected_runtime)
   {
      // SAFETY: Recheck visibility after checking the process and modules.
      if unsafe { IsWindowVisible(window) } != 0 {
         search.visible = true;
         return 0;
      }
      search.hidden = window;
   }
   1
}

fn matches_process(owner: u32, image: &Path, expected_runtime: Option<&Path>) -> bool {
   // SAFETY: Query-only access, never a process write or a window activation.
   let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner) };
   if process.is_null() {
      return false;
   }
   // Keep the process handle alive while taking its module snapshot so its
   // process ID cannot be reused between queries.
   let matches = matches_image(process, image)
      && expected_runtime.is_none_or(|runtime| has_loaded_runtime(owner, runtime));
   // SAFETY: Release the query handle opened above exactly once.
   unsafe { CloseHandle(process) };
   matches
}

fn matches_image(process: HANDLE, image: &Path) -> bool {
   let mut buffer = [0_u16; 1024];
   let mut len = 1024;
   // SAFETY: The process handle is live and len starts at the buffer's
   // capacity.
   let read =
      unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len) } != 0;
   read && matches_path(&buffer[..len as usize], image)
}

fn has_loaded_runtime(owner: u32, expected_runtime: &Path) -> bool {
   let Ok(size) = u32::try_from(size_of::<MODULEENTRY32W>()) else {
      return false;
   };
   // SAFETY: This is a read-only snapshot of modules for the window's process.
   let snapshot =
      unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, owner) };
   if snapshot == INVALID_HANDLE_VALUE {
      // A changing module list can fail the snapshot during startup. Let the
      // caller's bounded readiness poll try again.
      return false;
   }
   let mut entry = MODULEENTRY32W {
      dwSize: size,
      ..Default::default()
   };
   // SAFETY: The snapshot is valid and the entry carries its ABI size.
   let mut more = unsafe { Module32FirstW(snapshot, &raw mut entry) };
   let mut found = false;
   while more != 0 {
      if matches_module(&entry, owner, expected_runtime) {
         found = true;
         break;
      }
      // SAFETY: The snapshot and entry remain valid for the next read.
      more = unsafe { Module32NextW(snapshot, &raw mut entry) };
   }
   // SAFETY: Release the module snapshot exactly once.
   unsafe { CloseHandle(snapshot) };
   found
}

fn matches_module(entry: &MODULEENTRY32W, owner: u32, expected_runtime: &Path) -> bool {
   if entry.th32ProcessID != owner {
      return false;
   }
   // A path that fills the fixed buffer may have been truncated.
   let path = &entry.szExePath[..entry.szExePath.len() - 1];
   path
      .iter()
      .position(|&unit| unit == 0)
      .is_some_and(|end| matches_path(&path[..end], expected_runtime))
}

fn matches_path(reported: &[u16], expected: &Path) -> bool {
   let reported = OsString::from_wide(reported);
   let mut reported = Path::new(&reported).components();
   let mut expected = expected.components();
   let (Some(Component::Prefix(left)), Some(Component::Prefix(right))) =
      (reported.next(), expected.next())
   else {
      return false;
   };
   // The launcher canonicalizes the DLL path, which may add a verbatim prefix.
   let same_prefix = match (left.kind(), right.kind()) {
      (
         Prefix::Disk(left) | Prefix::VerbatimDisk(left),
         Prefix::Disk(right) | Prefix::VerbatimDisk(right),
      ) => left == right,
      (
         Prefix::UNC(left_host, left_share) | Prefix::VerbatimUNC(left_host, left_share),
         Prefix::UNC(right_host, right_share) | Prefix::VerbatimUNC(right_host, right_share),
      ) => {
         left_host.eq_ignore_ascii_case(right_host) && left_share.eq_ignore_ascii_case(right_share)
      },
      _ => left.as_os_str().eq_ignore_ascii_case(right.as_os_str()),
   };
   same_prefix
      && reported
         .as_path()
         .as_os_str()
         .eq_ignore_ascii_case(expected.as_path().as_os_str())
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
         && matches_process(entry.th32ProcessID, image, None)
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

fn locate<'a>(image: &'a Path, expected_runtime: Option<&'a Path>) -> super::Result<Search<'a>> {
   let mut search = Search {
      image,
      expected_runtime,
      visible: false,
      hidden: std::ptr::null_mut(),
   };
   // SAFETY: EnumWindows calls inspect with the unique pointer to our stack
   // value.
   let complete = unsafe { EnumWindows(Some(inspect), (&raw mut search) as LPARAM) };
   if complete == 0 && !search.visible {
      return Err(super::START);
   }
   Ok(search)
}

pub(super) fn running(image: &Path) -> super::Result<bool> {
   Ok(locate(image, None)?.visible)
}

/// The exact native image has a visible window and the requested runtime
/// loaded.
pub(super) fn ready(image: &Path, expected_runtime: &Path) -> super::Result<bool> {
   Ok(locate(image, Some(expected_runtime))?.visible)
}

pub(super) fn window_state(image: &Path) -> super::Result<super::ClientState> {
   let found = locate(image, None)?;
   Ok(if found.visible {
      super::ClientState::Open
   } else if found.hidden.is_null() {
      super::ClientState::Starting
   } else {
      super::ClientState::Hidden
   })
}

/// A user launching a second time after Close may have a tray-only window.
/// Never switch to a visible client or take keyboard focus from another app.
pub(super) fn reopen_tray(image: &Path) -> super::Result<bool> {
   let found = locate(image, None)?;
   if found.visible || found.hidden.is_null() {
      return Ok(false);
   }
   // SAFETY: Only the exact private Phoenix window above, without activation.
   if unsafe { ShowWindowAsync(found.hidden, SW_SHOWNA) } == 0 {
      return Err(super::START);
   }
   for _ in 0..20 {
      std::thread::sleep(std::time::Duration::from_millis(100));
      if running(image)? {
         return Ok(true);
      }
   }
   Err(super::START)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn module_must_match_the_window_owner_and_full_runtime_path() {
      let runtime = Path::new(r"C:\Profiles\Second\Runtime\phoenix.dll");
      let mut entry = MODULEENTRY32W {
         th32ProcessID: 42,
         ..Default::default()
      };
      for (unit, path_unit) in entry
         .szExePath
         .iter_mut()
         .zip(r"\\?\c:\profiles\second\Runtime\PHOENIX.DLL".encode_utf16())
      {
         *unit = path_unit;
      }
      assert!(matches_module(&entry, 42, runtime));
      assert!(!matches_module(&entry, 43, runtime));
      assert!(!matches_module(
         &entry,
         42,
         Path::new(r"C:\Profiles\Other\Runtime\phoenix.dll")
      ));
      assert!(!matches_module(&entry, 42, Path::new("phoenix.dll")));
   }

   #[test]
   fn matches_full_unc_path_with_or_without_verbatim_prefix() {
      let reported: Vec<_> = r"\\?\UNC\host\share\Runtime\phoenix.dll"
         .encode_utf16()
         .collect();
      assert!(matches_path(
         &reported,
         Path::new(r"\\HOST\share\Runtime\phoenix.dll")
      ));
      assert!(!matches_path(
         &reported,
         Path::new(r"\\host\other\Runtime\phoenix.dll")
      ));
   }

   #[test]
   fn module_path_must_fit_in_the_snapshot() {
      let mut entry = MODULEENTRY32W {
         th32ProcessID: 42,
         ..Default::default()
      };
      let last = entry.szExePath.len() - 1;
      let full = format!(
         r"C:\{}\phoenix.dll",
         "p".repeat(last - r"C:\\phoenix.dll".len())
      );
      for (unit, path_unit) in entry.szExePath.iter_mut().zip(full.encode_utf16()) {
         *unit = path_unit;
      }
      assert!(!matches_module(&entry, 42, Path::new(&full)));
   }
}
