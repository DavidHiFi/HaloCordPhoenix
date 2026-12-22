//! Keeps the Discord that Sunbird hooked the one that runs.
//!
//! Discord registers with Windows' restart manager, so after a crash Windows
//! starts `DiscordDevelopment.exe` again on its own, without Sunbird and with
//! no build-expiry patch. Discord is single-instance: when that copy takes
//! the lock first, the hooked start Sunbird's guard makes in the same moment
//! hands off to it and exits, leaving an expired, unhooked Discord on screen
//! (2026-12-22, loader 79bbdaa). Registering is made a no-op so Windows never
//! starts one, and before Discord's entry any unhooked copy of this same
//! executable is ended so this hooked one keeps the lock.

use std::{
   ffi::c_void,
   os::windows::ffi::OsStringExt as _,
   path::{
      Path,
      PathBuf,
   },
   ptr::{
      NonNull,
      null_mut,
   },
   sync::atomic::AtomicPtr,
};

use phoenix_hook::Inline;
use windows_sys::Win32::{
   Foundation::{
      CloseHandle,
      HANDLE,
      INVALID_HANDLE_VALUE,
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
         TH32CS_SNAPPROCESS,
      },
      LibraryLoader::{
         GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
         GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
         GetModuleFileNameW,
         GetModuleHandleExW,
         GetModuleHandleW,
         GetProcAddress,
      },
      Threading::{
         OpenProcess,
         PROCESS_NAME_WIN32,
         PROCESS_QUERY_LIMITED_INFORMATION,
         PROCESS_TERMINATE,
         QueryFullProcessImageNameW,
         TerminateProcess,
      },
   },
};

/// A process still loading its imports lists fewer modules than this; one
/// that has reached Discord's own code lists far more.
const SETTLED_MODULES: usize = 8;

static REGISTER_RESTART: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Turns Discord's `RegisterApplicationRestart` into a no-op that reports
/// success. Sunbird's guard relaunches a crashed Discord through Sunbird.
pub fn block_restart_registration() {
   let mut hooked = Vec::new();
   for module in [c"kernel32.dll", c"kernelbase.dll"] {
      let name = wide_c(module.to_bytes());
      // SAFETY: a NUL-terminated name; both are loaded in every process.
      let handle = unsafe { GetModuleHandleW(name.as_ptr()) };
      if handle.is_null() {
         continue;
      }
      // SAFETY: a live module and a NUL-terminated name.
      let Some(target) = (unsafe { GetProcAddress(handle, c"RegisterApplicationRestart".as_ptr().cast()) })
      else {
         continue;
      };
      let target = target as usize;
      if hooked.contains(&target) {
         continue;
      }
      let (Some(target_ptr), Some(detour)) = (
         NonNull::new(target as *mut c_void),
         NonNull::new((register_restart_detour as *const ()).cast_mut().cast()),
      ) else {
         continue;
      };
      // SAFETY: before Discord's threads run; the detour has the target's
      // signature and never calls the original.
      match unsafe { Inline::attach_into(target_ptr, detour, &REGISTER_RESTART) } {
         Ok(hook) => {
            std::mem::forget(hook);
            hooked.push(target);
         },
         Err(err) => log::warn!("could not block Windows restarting Discord without Sunbird: {err}"),
      }
   }
   if hooked.is_empty() {
      log::warn!("RegisterApplicationRestart not found, Windows may restart Discord without Sunbird");
   } else {
      log::info!("Windows restart registration off; Sunbird's guard restarts Discord");
   }
}

unsafe extern "system" fn register_restart_detour(_command: *const u16, _flags: u32) -> i32 {
   0
}

/// Ends every running copy of this executable that has settled without this
/// module loaded, so the hooked Discord takes the single-instance lock.
pub fn evict_unhooked() {
   let Some(own_module) = own_module_name() else {
      log::warn!("unhooked Discord check: cannot name this module");
      return;
   };
   let Ok(own_exe) = std::env::current_exe() else {
      return;
   };
   let own_pid = std::process::id();
   let Some(exe_name) = own_exe.file_name().map(|name| name.to_string_lossy().to_lowercase()) else {
      return;
   };
   for (pid, name) in processes() {
      if pid == own_pid || name.to_lowercase() != exe_name {
         continue;
      }
      // SAFETY: plain access rights for a process id; null on failure.
      let process = unsafe {
         OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pid)
      };
      if process.is_null() {
         continue;
      }
      let same_exe = image_path(process).is_some_and(|path| same_path(&path, &own_exe));
      let unhooked = same_exe
         && modules(pid).is_some_and(|modules| {
            modules.len() >= SETTLED_MODULES
               && !modules.iter().any(|module| module.eq_ignore_ascii_case(&own_module))
         });
      if unhooked {
         // SAFETY: a handle opened with PROCESS_TERMINATE.
         if unsafe { TerminateProcess(process, 1) } == 0 {
            log::warn!("Discord {pid} runs without Sunbird and could not be ended");
         } else {
            log::warn!("ended Discord {pid}, started without Sunbird, so this hooked one runs");
         }
      }
      // SAFETY: opened above.
      unsafe { CloseHandle(process) };
   }
}

fn own_module_name() -> Option<String> {
   let mut module = null_mut();
   // SAFETY: an address inside this module and an out pointer.
   let ok = unsafe {
      GetModuleHandleExW(
         GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
         (evict_unhooked as *const ()).cast(),
         &raw mut module,
      )
   };
   if ok == 0 {
      return None;
   }
   let mut buf = [0u16; 1024];
   // SAFETY: a live module and a buffer of the given length.
   let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
   if len == 0 || len >= buf.len() {
      return None;
   }
   let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]));
   path.file_name().map(|name| name.to_string_lossy().into_owned())
}

fn processes() -> Vec<(u32, String)> {
   let mut found = Vec::new();
   // SAFETY: a process snapshot of the whole system.
   let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
   if snapshot == INVALID_HANDLE_VALUE {
      return found;
   }
   let mut entry = PROCESSENTRY32W {
      dwSize: size_of::<PROCESSENTRY32W>() as u32,
      ..Default::default()
   };
   // SAFETY: a live snapshot and an entry with its size set.
   let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) } != 0;
   while more {
      found.push((entry.th32ProcessID, from_wide_z(&entry.szExeFile)));
      // SAFETY: as above.
      more = unsafe { Process32NextW(snapshot, &raw mut entry) } != 0;
   }
   // SAFETY: opened above.
   unsafe { CloseHandle(snapshot) };
   found
}

/// The modules `pid` has loaded, or `None` while it is too early in its start
/// to list them.
fn modules(pid: u32) -> Option<Vec<String>> {
   // SAFETY: a module snapshot of one process.
   let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) };
   if snapshot == INVALID_HANDLE_VALUE {
      return None;
   }
   let mut found = Vec::new();
   let mut entry = MODULEENTRY32W {
      dwSize: size_of::<MODULEENTRY32W>() as u32,
      ..Default::default()
   };
   // SAFETY: a live snapshot and an entry with its size set.
   let mut more = unsafe { Module32FirstW(snapshot, &raw mut entry) } != 0;
   while more {
      found.push(from_wide_z(&entry.szModule));
      // SAFETY: as above.
      more = unsafe { Module32NextW(snapshot, &raw mut entry) } != 0;
   }
   // SAFETY: opened above.
   unsafe { CloseHandle(snapshot) };
   Some(found)
}

fn image_path(process: HANDLE) -> Option<PathBuf> {
   let mut buf = [0u16; 1024];
   let mut len = buf.len() as u32;
   // SAFETY: a handle with query rights and a buffer of `len` units.
   let ok = unsafe {
      QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &raw mut len)
   };
   (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
}

fn same_path(a: &Path, b: &Path) -> bool {
   a.as_os_str()
      .to_string_lossy()
      .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

fn from_wide_z(units: &[u16]) -> String {
   let len = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
   String::from_utf16_lossy(&units[..len])
}

fn wide_c(bytes: &[u8]) -> Vec<u16> {
   bytes.iter().map(|&byte| u16::from(byte)).chain([0]).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_this_module_and_lists_its_own_modules() {
      assert!(own_module_name().is_some());
      let own = modules(std::process::id()).expect("own modules");
      assert!(own.len() >= SETTLED_MODULES, "{own:?}");
      assert!(processes().iter().any(|(pid, _)| *pid == std::process::id()));
   }

   #[test]
   fn registration_detour_reports_success() {
      // SAFETY: the detour reads nothing.
      assert_eq!(unsafe { register_restart_detour(std::ptr::null(), 0) }, 0);
   }
}
