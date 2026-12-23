//! What Setup does to the install folder. Plain `std`, so the tests run on
//! any temporary folder.

use std::{
   fs,
   io::{
      self,
      Write,
   },
   path::{
      Path,
      PathBuf,
   },
};

/// A file being written, renamed over its target once complete.
pub const FRESH: &str = ".setup-new";
/// Where a file in use goes while its replacement takes its place. Windows
/// renames a running exe or a mapped DLL, but won't delete or overwrite it.
pub const ASIDE: &str = ".old";
/// Setup's own copy in the install folder, which the Apps entry runs.
pub const SETUP: &str = "HaloCordPhoenix-Setup.exe";
pub const LOADER: &str = "phoenix.dll";
/// Every HaloCord plugin, which the client unpacks when it starts.
pub const PLUGINS: &str = "plugins.pack";
pub const VERSION: &str = "version.txt";
const MANAGED: [&str; 5] = [halocord_paths::LAUNCHER, LOADER, PLUGINS, SETUP, VERSION];
const MAX_ASIDES: u8 = 64;

/// The files Setup carries.
pub struct Payload<'a> {
   pub launcher: &'a [u8],
   pub loader:   &'a [u8],
   /// Empty in a local build made without the plugin pack.
   pub plugins:  &'a [u8],
   pub version:  &'a str,
}

impl Payload<'_> {
   /// A Setup built without `HCP_PAYLOAD_DIR` has nothing to install.
   pub const fn is_empty(&self) -> bool {
      self.launcher.is_empty() || self.loader.is_empty()
   }

   pub fn matches(&self, dir: &Path) -> bool {
      !self.is_empty()
         && (self.version.is_empty() || fs::read(dir.join(VERSION)).is_ok_and(|v| v == self.version.as_bytes()))
         && fs::read(dir.join(halocord_paths::LAUNCHER)).is_ok_and(|v| v == self.launcher)
         && fs::read(dir.join(LOADER)).is_ok_and(|v| v == self.loader)
         && (self.plugins.is_empty() || fs::read(dir.join(PLUGINS)).is_ok_and(|v| v == self.plugins))
   }
}

// A scanner or a concurrent checksum can briefly hold an executable without
// FILE_SHARE_DELETE. Wait for that reader, but never wait on unrelated errors.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
   for _ in 0..20 {
      match fs::rename(from, to) {
         Err(e) if e.raw_os_error() == Some(32) => std::thread::sleep(std::time::Duration::from_millis(100)),
         result => return result,
      }
   }
   fs::rename(from, to)
}

struct Replacement {
   name:      &'static str,
   previous:  Option<PathBuf>,
   published: bool,
}

fn place(dir: &Path, name: &'static str, bytes: &[u8], changes: &mut Vec<Replacement>) -> io::Result<()> {
   let target = dir.join(name);
   let existed = regular_file_exists(&target)?;
   if existed && fs::read(&target).is_ok_and(|old| old == bytes) {
      return Ok(());
   }
   let fresh = dir.join(format!("{name}{FRESH}"));
   if fs::symlink_metadata(&fresh).is_ok_and(|meta| meta.is_file()) {
      fs::remove_file(&fresh)?;
   }
   let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&fresh)?;
   let result = (|| {
      file.write_all(bytes)?;
      file.sync_all()?;
      drop(file);
      let previous = if existed {
         let old = free_aside(dir, name)?;
         move_file(&target, &old)?;
         Some(old)
      } else {
         None
      };
      let published = move_file(&fresh, &target);
      if published.is_ok() || previous.is_some() {
         changes.push(Replacement { name, previous, published: published.is_ok() });
      }
      published
   })();
   if result.is_err() {
      let _ = fs::remove_file(&fresh);
   }
   result
}

fn regular_file_exists(path: &Path) -> io::Result<bool> {
   match fs::symlink_metadata(path) {
      Ok(meta) if meta.is_file() => Ok(true),
      Ok(_) => Err(io::Error::other(format!("{} is not a regular file", path.display()))),
      Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
      Err(error) => Err(error),
   }
}

/// `name.old`, or `name.old2` and up while older ones are still in use.
fn free_aside(dir: &Path, name: &str) -> io::Result<PathBuf> {
   for n in 1..=MAX_ASIDES {
      let aside = if n == 1 {
         dir.join(format!("{name}{ASIDE}"))
      } else {
         dir.join(format!("{name}{ASIDE}{n}"))
      };
      match fs::symlink_metadata(&aside) {
         Ok(_) => (),
         Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(aside),
         Err(error) => return Err(error),
      }
   }
   Err(io::Error::other(format!("{name} has {MAX_ASIDES} occupied backup names")))
}

fn restore(dir: &Path, change: &Replacement) -> io::Result<()> {
   let target = dir.join(change.name);
   let occupied = regular_file_exists(&target)?;
   if occupied && !change.published {
      return Err(io::Error::new(io::ErrorKind::AlreadyExists, "The install path became occupied"));
   }
   let direct = match &change.previous {
      Some(old) => move_file(old, &target),
      None if occupied => fs::remove_file(&target),
      None => Ok(()),
   };
   if direct.is_ok() || !occupied {
      return direct;
   }

   // A client can start during Setup. If it mapped the replacement, park that
   // image the same way we parked the original before publishing it.
   let displaced = free_aside(dir, change.name)?;
   move_file(&target, &displaced)?;
   if let Some(old) = &change.previous
      && let Err(error) = move_file(old, &target)
   {
      let _ = move_file(&displaced, &target);
      return Err(error);
   }
   let _ = fs::remove_file(displaced);
   Ok(())
}

/// Cleans up staged files and old copies with a regular file in their place.
pub fn sweep(dir: &Path) {
   sweep_leftovers(dir, false);
}

fn sweep_leftovers(dir: &Path, uninstalling: bool) {
   let Ok(entries) = fs::read_dir(dir) else {
      return;
   };
   for entry in entries.flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      let ours = MANAGED.iter().any(|file| {
         let Some(suffix) = name.strip_prefix(file) else {
            return false;
         };
         suffix == FRESH
            || (suffix.strip_prefix(ASIDE).is_some_and(|number| {
               number.is_empty()
                  || number.parse::<u8>().is_ok_and(|n| (2..=MAX_ASIDES).contains(&n) && n.to_string() == number)
            }) && (uninstalling || regular_file_exists(&dir.join(file)).unwrap_or(false)))
      });
      if ours && entry.file_type().is_ok_and(|kind| kind.is_file()) {
         let _ = fs::remove_file(entry.path());
      }
   }
}

/// Installs or updates every file in `dir`, and copies `setup` (this
/// program) in as `HaloCordPhoenix-Setup.exe` unless it already runs from
/// there. Stops at the first file that can't be placed.
pub fn install(dir: &Path, payload: &Payload<'_>, setup: &Path) -> io::Result<()> {
   if payload.is_empty() {
      return Err(io::Error::other(
         "this Setup was built without HaloCord Phoenix inside it (HCP_PAYLOAD_DIR was unset)",
      ));
   }
   fs::create_dir_all(dir)?;
   let mut changes = Vec::new();
   let result: io::Result<()> = (|| {
      place(dir, LOADER, payload.loader, &mut changes)?;
      place(dir, halocord_paths::LAUNCHER, payload.launcher, &mut changes)?;
      if !same_file(setup, &dir.join(SETUP)) {
         place(dir, SETUP, &fs::read(setup)?, &mut changes)?;
      }
      if !payload.plugins.is_empty() {
         place(dir, PLUGINS, payload.plugins, &mut changes)?;
      }
      // Only advertise the new channel after every other file is ready.
      if !payload.version.is_empty() {
         place(dir, VERSION, payload.version.as_bytes(), &mut changes)?;
      }
      if !payload.matches(dir) {
         return Err(io::Error::other("The installed files did not match Setup."));
      }
      Ok(())
   })();
   if let Err(error) = result {
      let mut failed = Vec::new();
      for change in changes.iter().rev() {
         if let Err(restore_error) = restore(dir, change) {
            failed.push(format!("{} ({restore_error})", dir.join(change.name).display()));
         }
      }
      if !failed.is_empty() {
         return Err(io::Error::other(format!("{error}. Could not restore {}", failed.join(", "))));
      }
      return Err(error);
   }
   // Keep earlier recovery copies through failed retries. Once the payload
   // verifies, the installed names are authoritative and can retire old copies.
   sweep(dir);
   Ok(())
}

/// The version an install in `dir` has, when it has a launcher.
pub fn installed(dir: &Path) -> Option<String> {
   if !dir.join(halocord_paths::LAUNCHER).is_file() {
      return None;
   }
   let version = fs::read_to_string(dir.join(VERSION)).unwrap_or_default();
   Some(version.trim().to_owned())
}

/// Keep user files and caches. Only delete Setup's own copies.
pub fn remove(dir: &Path) -> Vec<PathBuf> {
   let mut left = Vec::new();
   sweep_leftovers(dir, true);
   for name in MANAGED {
      let path = dir.join(name);
      if let Err(e) = fs::remove_file(&path) && e.kind()!=io::ErrorKind::NotFound {
         left.push(path);
      }
   }
   let _ = fs::remove_dir(dir);
   left
}

/// Folder size in KiB, for the Apps list.
pub fn size_kib(dir: &Path) -> u64 {
   fn walk(dir: &Path) -> u64 {
      fs::read_dir(dir).map_or(0, |entries| {
         entries
            .flatten()
            .map(|entry| match entry.file_type() {
               Ok(kind) if kind.is_dir() => walk(&entry.path()),
               Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
               Err(_) => 0,
            })
            .sum()
      })
   }
   walk(dir).div_ceil(1024)
}

pub fn same_file(a: &Path, b: &Path) -> bool {
   match (a.canonicalize(), b.canonicalize()) {
      (Ok(a), Ok(b)) => a == b,
      _ => false,
   }
}

/// Lower-cased with one kind of separator: Windows treats both the same.
fn key(path: &Path) -> String {
   let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
   path.trim_end_matches('/').to_owned()
}

/// Whether two paths name one folder, whether or not it exists yet.
pub fn same_folder(a: &Path, b: &Path) -> bool {
   same_file(a, b) || key(a) == key(b)
}

/// Whether an install may move from `current` to `new`. A folder holding
/// anything else is refused, so HaloCord never mixes with other files.
pub fn usable(new: &Path, current: &Path) -> Result<(), String> {
   if same_folder(new, current) {
      return Ok(());
   }
   let holds = |a: &Path, b: &Path| key(b).starts_with(&format!("{}/", key(a)));
   if holds(new, current) || holds(current, new) {
      return Err("That folder is inside the current HaloCord folder. Pick another one.".into());
   }
   if !new.exists() {
      return Ok(());
   }
   let mut entries = fs::read_dir(new).map_err(|err| format!("Setup can't use {}: {err}", new.display()))?;
   // Uninstalling leaves the Discord record, so that folder can be used again.
   let ours = new.join(halocord_paths::LAUNCHER).is_file() || new.join("discord.txt").is_file();
   if entries.next().is_some() && !ours {
      return Err(format!(
         "{} already has other files in it. Pick an empty folder.",
         new.display()
      ));
   }
   Ok(())
}

/// Moves the install in `old` to `new`, with the Discord builds and the record
/// of which Discord it starts. Nothing moves while a file in `old` is in use.
pub fn relocate(old: &Path, new: &Path) -> Result<(), String> {
   if !old.is_dir() {
      return Ok(());
   }
   let fail = |err: std::io::Error| format!("Couldn't move HaloCord to {}: {err}", new.display());
   // Windows won't rename a folder while anything in it is open.
   let mut probe = old.as_os_str().to_owned();
   probe.push(".moving");
   fs::rename(old, &probe)
      .map_err(|_| "HaloCord is in use. Close Discord, then try again.".to_owned())?;
   fs::rename(&probe, old).map_err(fail)?;
   if let Some(parent) = new.parent() {
      fs::create_dir_all(parent).map_err(fail)?;
   }
   // Only succeeds on an empty folder, which the rename below needs gone.
   let _ = fs::remove_dir(new);
   let fresh = !new.exists();
   if !fresh || fs::rename(old, new).is_err() {
      // Another drive, or an earlier install already there.
      if let Err(err) = copy_missing(old, new) {
         if fresh {
            let _ = fs::remove_dir_all(new);
         }
         return Err(fail(err));
      }
      let _ = fs::remove_dir_all(old);
   }
   follow_record(old, new).map_err(fail)
}

/// Copies what `to` doesn't have yet.
fn copy_missing(from: &Path, to: &Path) -> std::io::Result<()> {
   fs::create_dir_all(to)?;
   for entry in fs::read_dir(from)? {
      let entry = entry?;
      let target = to.join(entry.file_name());
      if entry.file_type()?.is_dir() {
         copy_missing(&entry.path(), &target)?;
      } else if !target.exists() {
         fs::copy(entry.path(), target)?;
      }
   }
   Ok(())
}

/// `discord.txt` can name a Discord build inside the folder that just moved.
fn follow_record(old: &Path, new: &Path) -> std::io::Result<()> {
   let record = new.join("discord.txt");
   let Ok(saved) = fs::read_to_string(&record) else {
      return Ok(());
   };
   let saved = saved.trim();
   let old = old.to_string_lossy();
   match saved.get(..old.len()) {
      Some(head) if head.eq_ignore_ascii_case(&old) => {
         let rest = saved[old.len()..].trim_start_matches(['\\', '/']);
         let moved = if rest.is_empty() { new.to_path_buf() } else { new.join(rest) };
         fs::write(record, moved.as_os_str().as_encoded_bytes())
      },
      _ => Ok(()),
   }
}

/// Whether `path` lies inside `dir`.
pub fn inside(path: &Path, dir: &Path) -> bool {
   match (path.canonicalize(), dir.canonicalize()) {
      (Ok(path), Ok(dir)) => path.starts_with(dir),
      _ => false,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn scratch(tag: &str) -> PathBuf {
      let dir = std::env::temp_dir().join(format!("hcp-setup-{tag}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      dir
   }

   fn payload() -> Payload<'static> {
      Payload {
         launcher: b"MZ launcher",
         loader:   b"MZ loader",
         plugins:  b"HCPACK1\n plugins",
         version:  "2026.12.18-test",
      }
   }

   fn setup_exe(dir: &Path) -> PathBuf {
      let exe = dir.join("downloads").join(SETUP);
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(&exe, b"MZ setup").unwrap();
      exe
   }

   #[test]
   fn moving_takes_every_file_and_the_saved_discord() {
      let root = scratch("move");
      let setup = setup_exe(&root);
      let old = root.join("HaloCordPhoenix");
      let new = root.join("games").join("HaloCordPhoenix");
      install(&old, &payload(), &setup).unwrap();
      let build = old.join("discord").join("2.0.1");
      fs::create_dir_all(&build).unwrap();
      fs::write(build.join("Discord.exe"), b"MZ discord").unwrap();
      fs::write(old.join("discord.txt"), build.to_string_lossy().as_bytes()).unwrap();

      usable(&new, &old).unwrap();
      relocate(&old, &new).unwrap();

      assert!(!old.exists());
      assert!(payload().matches(&new));
      assert!(new.join("discord").join("2.0.1").join("Discord.exe").is_file());
      let saved = fs::read_to_string(new.join("discord.txt")).unwrap();
      assert_eq!(Path::new(&saved), new.join("discord").join("2.0.1"));
      let _ = fs::remove_dir_all(root);
   }

   #[test]
   fn a_folder_with_other_files_is_refused() {
      let root = scratch("usable");
      let current = root.join("current").join("HaloCordPhoenix");
      let other = root.join("mine").join("HaloCordPhoenix");
      fs::create_dir_all(&current).unwrap();
      fs::create_dir_all(&other).unwrap();
      usable(&other, &current).expect("an empty folder is fine");
      fs::write(other.join("thesis.docx"), b"keep me").unwrap();
      assert!(usable(&other, &current).is_err());
      assert!(usable(&current.join("HaloCordPhoenix"), &current).is_err());
      usable(&current, &current).expect("staying put is fine");
      let _ = fs::remove_dir_all(root);
   }

   #[test]
   fn a_missing_or_changed_component_needs_repair() {
      let root = scratch("repair");
      let setup = setup_exe(&root);
      let dir = root.join("HaloCordPhoenix");
      for name in [LOADER, halocord_paths::LAUNCHER, PLUGINS, VERSION] {
         install(&dir, &payload(), &setup).unwrap();
         assert!(payload().matches(&dir));
         fs::write(dir.join(name), b"wrong").unwrap();
         assert!(!payload().matches(&dir));
         fs::remove_file(dir.join(name)).unwrap();
         assert!(!payload().matches(&dir));
      }
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn fresh_install_puts_every_file_in_place() {
      let root = scratch("fresh");
      let dir = root.join("HaloCordPhoenix");
      install(&dir, &payload(), &setup_exe(&root)).unwrap();
      assert_eq!(fs::read(dir.join(halocord_paths::LAUNCHER)).unwrap(), b"MZ launcher");
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"MZ loader");
      assert_eq!(fs::read(dir.join(SETUP)).unwrap(), b"MZ setup");
      assert_eq!(installed(&dir).as_deref(), Some("2026.12.18-test"));
      let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
      assert_eq!(names.len(), 5, "no temporary files left: {names:?}");
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn update_replaces_files_and_keeps_the_rest() {
      let root = scratch("update");
      let dir = root.join("HaloCordPhoenix");
      fs::create_dir_all(dir.join("discord")).unwrap();
      fs::write(dir.join(LOADER), b"old loader").unwrap();
      fs::write(dir.join("discord.txt"), b"C:\\Discord").unwrap();
      fs::write(dir.join("discord").join("staged"), b"build").unwrap();
      install(&dir, &payload(), &setup_exe(&root)).unwrap();
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"MZ loader");
      assert_eq!(fs::read(dir.join("discord.txt")).unwrap(), b"C:\\Discord");
      assert_eq!(fs::read(dir.join("discord").join("staged")).unwrap(), b"build");
      assert!(!dir.join(format!("{LOADER}{ASIDE}")).exists());
      fs::remove_dir_all(root).unwrap();
   }

   #[cfg(windows)]
   #[test]
   fn update_works_while_the_old_loader_is_open() {
      use std::os::windows::fs::OpenOptionsExt;
      let root = scratch("busy");
      let dir = root.join("HaloCordPhoenix");
      fs::create_dir_all(&dir).unwrap();
      fs::write(dir.join(LOADER), b"old loader").unwrap();
      // Like a mapped DLL: others may read and rename it, not write it.
      const FILE_SHARE_READ: u32 = 1;
      const FILE_SHARE_DELETE: u32 = 4;
      let held = fs::OpenOptions::new()
         .read(true)
         .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
         .open(dir.join(LOADER))
         .unwrap();
      install(&dir, &payload(), &setup_exe(&root)).unwrap();
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"MZ loader");
      drop(held);
      sweep(&dir);
      assert!(!dir.join(format!("{LOADER}{ASIDE}")).exists());
      fs::remove_dir_all(root).unwrap();
   }

   #[cfg(windows)]
   mod mapped_images {
      use super::*;
      use std::{
         ffi::c_void,
         io::Read,
         os::windows::{ffi::OsStrExt, process::CommandExt},
         process::{Command, Stdio},
      };

      #[link(name = "kernel32")]
      unsafe extern "system" {
         fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
         fn FreeLibrary(module: *mut c_void) -> i32;
      }

      struct LoadedDll(*mut c_void);

      impl LoadedDll {
         fn open(path: &Path) -> Self {
            const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            // The path is absolute and NUL-terminated. Resolve dependencies from System32.
            let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            assert!(!module.is_null(), "could not map {}: {}", path.display(), io::Error::last_os_error());
            Self(module)
         }
      }

      impl Drop for LoadedDll {
         fn drop(&mut self) {
            // This handle came from a successful LoadLibraryExW call.
            unsafe { FreeLibrary(self.0) };
         }
      }

      fn system_dll() -> Vec<u8> {
         let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
         fs::read(windows.join("System32").join("version.dll")).unwrap()
      }

      const CHILD_ENV: &str = "HCP_SETUP_MAPPED_LAUNCHER_CHILD";

      #[test]
      fn launcher_child() {
         if std::env::var_os(CHILD_ENV).is_some() {
            let mut signal = [0];
            io::stdin().read_exact(&mut signal).unwrap();
            assert_eq!(signal, [1]);
         }
      }

      #[test]
      fn install_replaces_a_running_exe_and_loaded_dll() {
         const CREATE_NO_WINDOW: u32 = 0x0800_0000;
         let root = scratch("mapped-install");
         let dir = root.join("app");
         fs::create_dir_all(&dir).unwrap();
         let launcher = dir.join(halocord_paths::LAUNCHER);
         let loader = dir.join(LOADER);
         fs::copy(std::env::current_exe().unwrap(), &launcher).unwrap();
         fs::write(&loader, system_dll()).unwrap();
         let dll = LoadedDll::open(&loader);
         let test = module_path!().split_once("::").unwrap().1;
         let mut child = Command::new(&launcher)
            .args(["--exact", &format!("{test}::launcher_child")])
            .env(CHILD_ENV, "1")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();

         install(&dir, &payload(), &setup_exe(&root)).unwrap();
         assert!(payload().matches(&dir));
         let parked_exe = dir.join(format!("{}{ASIDE}", halocord_paths::LAUNCHER));
         let parked_dll = dir.join(format!("{LOADER}{ASIDE}"));
         assert!(parked_exe.is_file());
         assert!(parked_dll.is_file());
         child.stdin.take().unwrap().write_all(&[1]).unwrap();
         let output = child.wait_with_output().unwrap();
         assert!(output.status.success());
         assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
         drop(dll);
         sweep(&dir);
         assert!(!parked_exe.exists());
         assert!(!parked_dll.exists());
         fs::remove_dir_all(root).unwrap();
      }

      #[test]
      fn rollback_parks_a_replacement_that_has_already_loaded() {
         let root = scratch("mapped-rollback");
         let bytes = system_dll();
         for previous in [None, Some(b"old loader")] {
            let dir = root.join(if previous.is_some() { "update" } else { "fresh" });
            fs::create_dir_all(&dir).unwrap();
            let target = dir.join(LOADER);
            if let Some(previous) = previous {
               fs::write(&target, previous).unwrap();
            }
            let mut changes = Vec::new();
            place(&dir, LOADER, &bytes, &mut changes).unwrap();
            let dll = LoadedDll::open(&target);

            restore(&dir, &changes[0]).unwrap();
            assert_eq!(fs::read(&target).ok().as_deref(), previous.map(|bytes| bytes.as_slice()));
            let parked = dir.join(format!("{LOADER}{ASIDE}{}", if previous.is_some() { "2" } else { "" }));
            assert_eq!(fs::read(parked).unwrap(), bytes);
            drop(dll);
         }
         fs::remove_dir_all(root).unwrap();
      }
   }

   #[test]
   fn failed_setup_copy_restores_every_binary_and_version() {
      let root = scratch("rollback");
      let dir = root.join("app");
      let old = Payload { launcher: b"original", loader: b"old", plugins: b"old pack", version: "stable" };
      install(&dir, &old, &setup_exe(&root)).unwrap();
      assert!(install(&dir, &payload(), &root.join("missing")).is_err());
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"old");
      assert_eq!(fs::read(dir.join(halocord_paths::LAUNCHER)).unwrap(), b"original");
      assert_eq!(installed(&dir).as_deref(), Some("stable"));
      assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn blocked_version_write_restores_every_file() {
      let root = scratch("late-rollback");
      let dir = root.join("app");
      let setup = setup_exe(&root);
      let old = Payload { launcher: b"original", loader: b"old", plugins: b"old pack", version: "stable" };
      install(&dir, &old, &setup).unwrap();
      fs::write(&setup, b"new setup").unwrap();
      let blocker = dir.join(format!("{VERSION}{FRESH}"));
      fs::create_dir(&blocker).unwrap();

      assert!(install(&dir, &payload(), &setup).is_err());
      assert!(old.matches(&dir));
      assert_eq!(fs::read(dir.join(SETUP)).unwrap(), b"MZ setup");
      assert!(blocker.is_dir());
      assert_eq!(fs::read_dir(&dir).unwrap().count(), 6);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn failed_install_keeps_a_directory_at_a_payload_path() {
      let root = scratch("payload-directory");
      let dir = root.join("app");
      let launcher = dir.join(halocord_paths::LAUNCHER);
      fs::create_dir_all(&launcher).unwrap();
      fs::write(launcher.join("keep"), b"user file").unwrap();
      fs::write(dir.join(LOADER), b"old loader").unwrap();

      assert!(install(&dir, &payload(), &setup_exe(&root)).is_err());
      assert_eq!(fs::read(launcher.join("keep")).unwrap(), b"user file");
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"old loader");
      assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn sweep_and_failed_retry_keep_parked_copies_without_a_target() {
      let root = scratch("parked-recovery");
      let dir = root.join("app");
      fs::create_dir_all(&dir).unwrap();
      let old = dir.join(format!("{LOADER}{ASIDE}"));
      let old2 = dir.join(format!("{LOADER}{ASIDE}2"));
      fs::write(&old, b"parked loader").unwrap();
      fs::write(&old2, b"another parked loader").unwrap();
      fs::write(dir.join(format!("{LOADER}{FRESH}")), b"unfinished").unwrap();

      sweep(&dir);
      assert!(!dir.join(format!("{LOADER}{FRESH}")).exists());
      assert!(install(&dir, &payload(), &root.join("missing")).is_err());
      assert_eq!(fs::read(&old).unwrap(), b"parked loader");
      assert_eq!(fs::read(&old2).unwrap(), b"another parked loader");
      assert!(!dir.join(LOADER).exists());

      fs::write(dir.join(LOADER), b"current loader").unwrap();
      assert!(install(&dir, &payload(), &root.join("missing")).is_err());
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"current loader");
      assert_eq!(fs::read(&old).unwrap(), b"parked loader");
      assert_eq!(fs::read(&old2).unwrap(), b"another parked loader");

      install(&dir, &payload(), &setup_exe(&root)).unwrap();
      assert!(payload().matches(&dir));
      assert!(!old.exists());
      assert!(!old2.exists());
      fs::remove_dir_all(root).unwrap();
   }

   #[cfg(windows)]
   #[test]
   fn short_lived_checksum_reader_does_not_break_switching() {
      use std::os::windows::fs::OpenOptionsExt;
      let root = scratch("checksum");
      let dir = root.join("app");
      let setup = setup_exe(&root);
      install(&dir, &payload(), &setup).unwrap();
      fs::write(&setup, b"new setup").unwrap();
      let handle = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join(SETUP)).unwrap();
      let reader = std::thread::spawn(move || {
         std::thread::sleep(std::time::Duration::from_millis(350));
         drop(handle);
      });
      install(&dir, &payload(), &setup).unwrap();
      reader.join().unwrap();
      assert_eq!(fs::read(dir.join(SETUP)).unwrap(), b"new setup");
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn same_bytes_are_left_alone() {
      let root = scratch("same");
      fs::write(root.join(LOADER), b"MZ loader").unwrap();
      let before = fs::metadata(root.join(LOADER)).unwrap().modified().unwrap();
      place(&root, LOADER, b"MZ loader", &mut Vec::new()).unwrap();
      assert_eq!(fs::metadata(root.join(LOADER)).unwrap().modified().unwrap(), before);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn an_empty_payload_installs_nothing() {
      let root = scratch("empty");
      let dir = root.join("HaloCordPhoenix");
      let empty = Payload { launcher: b"", loader: b"", plugins: b"", version: "" };
      assert!(install(&dir, &empty, &setup_exe(&root)).is_err());
      assert!(!dir.exists());
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn sweep_removes_only_setup_leftovers() {
      let root = scratch("sweep");
      for name in ["phoenix.dll.old", "phoenix.dll.old3", "HaloCordPhoenix.exe.setup-new", "discord.txt", "phoenix.dll"] {
         fs::write(root.join(name), b"x").unwrap();
      }
      sweep(&root);
      let mut names: Vec<_> = fs::read_dir(&root)
         .unwrap()
         .flatten()
         .map(|e| e.file_name().to_string_lossy().into_owned())
         .collect();
      names.sort();
      assert_eq!(names, ["discord.txt", "phoenix.dll"]);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn remove_preserves_unrelated_files_and_profile() {
      let root = scratch("remove");
      let dir = root.join("HaloCordPhoenix");
      install(&dir, &payload(), &setup_exe(&root)).unwrap();
      fs::create_dir_all(dir.join("discord").join("2.0.1")).unwrap();
      fs::write(dir.join("discord").join("2.0.1").join("a"), b"x").unwrap();
      fs::write(dir.join("phoenix.dll.old-notes"), b"keep").unwrap();
      let login = root.join("DiscordPhoenix").join("accounts.json");
      fs::create_dir_all(login.parent().unwrap()).unwrap();
      fs::write(&login, b"{}").unwrap();
      assert!(remove(&dir).is_empty());
      assert!(!dir.join(LOADER).exists());
      assert!(dir.join("discord").join("2.0.1").join("a").is_file());
      assert!(dir.join("phoenix.dll.old-notes").is_file());
      assert!(login.is_file());
      assert!(size_kib(&root) > 0);
      fs::remove_dir_all(root).unwrap();
   }

   #[test]
   fn inside_checks_the_real_folder() {
      let root = scratch("inside");
      let exe = setup_exe(&root);
      assert!(inside(&exe, &root));
      assert!(!inside(&root, &exe));
      assert!(!inside(&root.join("missing"), &root));
      fs::remove_dir_all(root).unwrap();
   }
}
