//! The Windows side of Setup: the Apps entry, and running the installed
//! launcher with no window.

use std::{
   env,
   ffi::{
      OsStr,
      c_void,
   },
   fs,
   io,
   os::windows::{
      ffi::OsStrExt,
      process::CommandExt,
   },
   path::{
      Path,
      PathBuf,
   },
   process::Command,
   thread,
   time::{
      Duration,
      Instant,
   },
};

use crate::files;

type Hkey = isize;
/// `HKEY_CURRENT_USER`, a sign-extended predefined handle.
const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32.cast_signed() as isize;
const KEY_WRITE: u32 = 0x2_0006;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// The per-user Apps entry. HKCU needs no admin rights.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\HaloCordPhoenix";

#[link(name = "advapi32")]
unsafe extern "system" {
   fn RegCreateKeyExW(
      key: Hkey,
      subkey: *const u16,
      reserved: u32,
      class: *const u16,
      options: u32,
      access: u32,
      security: *const c_void,
      result: *mut Hkey,
      disposition: *mut u32,
   ) -> i32;
   fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> i32;
   fn RegCloseKey(key: Hkey) -> i32;
   fn RegDeleteTreeW(key: Hkey, subkey: *const u16) -> i32;
}

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
   text.as_ref().encode_wide().chain([0]).collect()
}

/// `%LOCALAPPDATA%`, never empty, so nothing lands beside the current folder.
pub fn local() -> io::Result<PathBuf> {
   env::var_os("LOCALAPPDATA")
      .filter(|dir| !dir.is_empty())
      .map(PathBuf::from)
      .ok_or_else(|| io::Error::other("Windows didn't say where your AppData folder is (LOCALAPPDATA is unset)"))
}

/// One value of the Apps entry.
pub enum Value {
   Text(String),
   Number(u32),
}

/// What Settings → Apps shows and runs for an install in `dir`.
pub fn entry(dir: &Path, version: &str, size_kib: u64) -> Vec<(&'static str, Value)> {
   let setup = dir.join(files::SETUP);
   let launcher = dir.join(halocord_paths::LAUNCHER);
   let version = if version.is_empty() { env!("CARGO_PKG_VERSION") } else { version };
   vec![
      ("DisplayName", Value::Text("HaloCord".into())),
      ("DisplayVersion", Value::Text(version.into())),
      ("Publisher", Value::Text("HaloCord".into())),
      ("DisplayIcon", Value::Text(format!("{},0", launcher.display()))),
      ("InstallLocation", Value::Text(dir.display().to_string())),
      ("UninstallString", Value::Text(format!("\"{}\" --uninstall", setup.display()))),
      ("QuietUninstallString", Value::Text(format!("\"{}\" --uninstall --quiet", setup.display()))),
      ("URLInfoAbout", Value::Text("https://github.com/DavidHiFi/HaloCordPhoenix".into())),
      ("HelpLink", Value::Text("https://github.com/DavidHiFi/HaloCordPhoenix/issues".into())),
      ("ModifyPath", Value::Text(format!("\"{}\"", setup.display()))),
      ("NoModify", Value::Number(0)),
      ("NoRepair", Value::Number(1)),
      ("EstimatedSize", Value::Number(u32::try_from(size_kib).unwrap_or(u32::MAX))),
   ]
}

pub fn write_entry(key: &str, values: &[(&str, Value)]) -> io::Result<()> {
   let mut handle: Hkey = 0;
   // SAFETY: the key name is NUL-terminated and `handle` outlives the call.
   let status = unsafe {
      RegCreateKeyExW(
         HKEY_CURRENT_USER,
         wide(key).as_ptr(),
         0,
         std::ptr::null(),
         0,
         KEY_WRITE,
         std::ptr::null(),
         &raw mut handle,
         std::ptr::null_mut(),
      )
   };
   if status != 0 {
      return Err(io::Error::from_raw_os_error(status));
   }
   let mut result = Ok(());
   for (name, value) in values {
      let (kind, bytes) = match value {
         Value::Text(text) => (REG_SZ, wide(text).iter().flat_map(|unit| unit.to_le_bytes()).collect::<Vec<u8>>()),
         Value::Number(number) => (REG_DWORD, number.to_le_bytes().to_vec()),
      };
      // SAFETY: `handle` is open, and the name and data outlive the call.
      let status = unsafe {
         RegSetValueExW(
            handle,
            wide(name).as_ptr(),
            0,
            kind,
            bytes.as_ptr(),
            u32::try_from(bytes.len()).unwrap_or(u32::MAX),
         )
      };
      if status != 0 && result.is_ok() {
         result = Err(io::Error::from_raw_os_error(status));
      }
   }
   // SAFETY: `handle` came from RegCreateKeyExW above.
   unsafe { RegCloseKey(handle) };
   result
}

/// Removes the Apps entry. One that is already gone counts as removed.
pub fn delete_entry(key: &str) -> io::Result<()> {
   const ERROR_FILE_NOT_FOUND: i32 = 2;
   // SAFETY: the key name is NUL-terminated and outlives the call.
   match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) } {
      0 | ERROR_FILE_NOT_FOUND => Ok(()),
      status => Err(io::Error::from_raw_os_error(status)),
   }
}

/// Runs the installed launcher with `args` and no window, and waits up to a
/// minute for it. Returns its exit code.
pub fn run_launcher(dir: &Path, args: &[impl AsRef<OsStr>]) -> io::Result<i32> {
   let mut child = Command::new(dir.join(halocord_paths::LAUNCHER))
      .args(args)
      .current_dir(dir)
      .creation_flags(CREATE_NO_WINDOW)
      .spawn()?;
   let start = Instant::now();
   loop {
      if let Some(status) = child.try_wait()? {
         return Ok(status.code().unwrap_or(-1));
      }
      if start.elapsed() > Duration::from_secs(60) {
         let _ = child.kill();
         return Err(io::Error::other("the launcher did not finish within a minute"));
      }
      thread::sleep(Duration::from_millis(100));
   }
}

/// Starts Discord through the installed launcher and does not wait.
pub fn open(dir: &Path) -> io::Result<()> {
   Command::new(dir.join(halocord_paths::LAUNCHER))
      .current_dir(dir)
      .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
      .spawn()
      .map(drop)
}

/// The installed Setup can't delete itself, so uninstalling from the install
/// folder hands over to a copy in `%TEMP%`. Returns `true` when this process
/// should exit and leave the work to that copy.
pub fn hand_over(dir: &Path, args: &[String]) -> io::Result<bool> {
   let me = env::current_exe()?;
   if !files::inside(&me, dir) {
      return Ok(false);
   }
   let copy = env::temp_dir().join(format!("HaloCordPhoenix-Setup-{}.exe", std::process::id()));
   fs::copy(&me, &copy)?;
   Command::new(&copy)
      .args(args)
      .arg("--cleanup-self")
      .current_dir(env::temp_dir())
      .creation_flags(DETACHED_PROCESS)
      .spawn()?;
   Ok(true)
}

/// Deletes this temporary copy once it has exited, through a hidden `cmd`.
pub fn delete_self_later() {
   let Ok(me) = env::current_exe() else {
      return;
   };
   if me.starts_with(env::temp_dir()) {
      delete_after_exit(&me, None);
   }
}

/// Deletes `file` a few seconds after this process exits, then `dir` if it
/// is empty by then, through a hidden `cmd`.
pub fn delete_after_exit(file: &Path, dir: Option<&Path>) {
   let mut script = format!("ping -n 3 127.0.0.1 >nul & del /f /q \"{}\"", file.display());
   if let Some(dir) = dir {
      script.push_str(&format!(" & rmdir \"{}\"", dir.display()));
   }
   let _ = Command::new("cmd.exe")
      .args(["/d", "/c"])
      .raw_arg(script)
      .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
      .spawn();
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn entry_runs_the_copy_in_the_install_folder() {
      let dir = Path::new(r"C:\Users\me\AppData\Local\HaloCordPhoenix");
      let values = entry(dir, "", 2048);
      let text = |name: &str| {
         values.iter().find_map(|(key, value)| match value {
            Value::Text(text) if *key == name => Some(text.clone()),
            _ => None,
         })
      };
      assert_eq!(
         text("UninstallString").unwrap(),
         r#""C:\Users\me\AppData\Local\HaloCordPhoenix\HaloCordPhoenix-Setup.exe" --uninstall"#
      );
      assert!(text("QuietUninstallString").unwrap().ends_with("--uninstall --quiet"));
      assert_eq!(text("DisplayName").as_deref(), Some("HaloCord"));
      assert_eq!(text("ModifyPath").unwrap(), format!("\"{}\"", dir.join(files::SETUP).display()));
      assert_eq!(text("DisplayVersion").unwrap(), env!("CARGO_PKG_VERSION"));
      assert!(text("DisplayIcon").unwrap().ends_with(r"HaloCordPhoenix.exe,0"));
      assert!(values.iter().any(|(key, value)| *key == "EstimatedSize" && matches!(value, Value::Number(2048))));
   }

   #[test]
   fn entry_round_trips_through_a_scratch_key() {
      let key = format!(r"Software\HaloCordPhoenix-setup-test-{}", std::process::id());
      write_entry(&key, &entry(Path::new(r"C:\x"), "1.2.3", 1)).unwrap();
      delete_entry(&key).unwrap();
      delete_entry(&key).unwrap();
   }
}
