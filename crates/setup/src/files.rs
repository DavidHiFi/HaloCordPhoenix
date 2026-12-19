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
pub const VERSION: &str = "version.txt";

/// The files Setup carries.
pub struct Payload<'a> {
   pub launcher: &'a [u8],
   pub loader:   &'a [u8],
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
   target: PathBuf,
   previous: Option<PathBuf>,
}

fn place(dir: &Path, name: &str, bytes: &[u8], changes: &mut Vec<Replacement>) -> io::Result<()> {
   let target = dir.join(name);
   if fs::read(&target).is_ok_and(|old| old == bytes) {
      return Ok(());
   }
   let fresh = dir.join(format!("{name}{FRESH}"));
   let result = (|| {
      write_synced(&fresh, bytes)?;
      let previous = if target.try_exists()? {
         let old = free_aside(dir, name)?;
         move_file(&target, &old)?;
         Some(old)
      } else {
         None
      };
      changes.push(Replacement { target: target.clone(), previous });
      move_file(&fresh, &target)
   })();
   if result.is_err() {
      let _ = fs::remove_file(&fresh);
   }
   result
}

/// `name.old`, or `name.old2` and up while older ones are still in use.
fn free_aside(dir: &Path, name: &str) -> io::Result<PathBuf> {
   for n in 1..=64 {
      let aside = if n == 1 {
         dir.join(format!("{name}{ASIDE}"))
      } else {
         dir.join(format!("{name}{ASIDE}{n}"))
      };
      if !aside.exists() || fs::remove_file(&aside).is_ok() {
         return Ok(aside);
      }
   }
   Err(io::Error::other(format!("{name} has 64 old copies still in use")))
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
   let mut file = fs::File::create(path)?;
   file.write_all(bytes)?;
   file.sync_all()
}

/// Deletes what earlier updates left aside, where nothing holds it now.
pub fn sweep(dir: &Path) {
   let Ok(entries) = fs::read_dir(dir) else {
      return;
   };
   for entry in entries.flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      let ours = [halocord_paths::LAUNCHER, LOADER, SETUP, VERSION]
         .iter()
         .any(|file| name.strip_prefix(&format!("{file}{ASIDE}")).is_some_and(|s| {
            s.is_empty() || s.parse::<u8>().is_ok_and(|n| (2..=64).contains(&n) && n.to_string()==s)
         }) || name.as_ref() == format!("{file}{FRESH}"));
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
   sweep(dir);
   let mut changes = Vec::new();
   let result: io::Result<()> = (|| {
      place(dir, LOADER, payload.loader, &mut changes)?;
      place(dir, halocord_paths::LAUNCHER, payload.launcher, &mut changes)?;
      if !same_file(setup, &dir.join(SETUP)) {
         place(dir, SETUP, &fs::read(setup)?, &mut changes)?;
      }
      // Only advertise the new channel after all three binaries are ready.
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
      for change in changes.into_iter().rev() {
         let restored = match change.previous {
            Some(old) => move_file(&old, &change.target),
            None => fs::remove_file(&change.target).or_else(|err| {
               if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
            }),
         };
         if restored.is_err() {
            failed.push(change.target.display().to_string());
         }
      }
      if !failed.is_empty() {
         return Err(io::Error::other(format!("{error}. Could not restore {}", failed.join(", "))));
      }
      return Err(error);
   }
   for change in changes {
      if let Some(old) = change.previous {
         let _ = fs::remove_file(old);
      }
   }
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
   sweep(dir);
   for name in [halocord_paths::LAUNCHER, LOADER, SETUP, VERSION] {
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
   fn a_missing_or_changed_component_needs_repair() {
      let root = scratch("repair");
      let setup = setup_exe(&root);
      let dir = root.join("HaloCordPhoenix");
      for name in [LOADER, halocord_paths::LAUNCHER, VERSION] {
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
      assert_eq!(names.len(), 4, "no temporary files left: {names:?}");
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

   #[test]
   fn failed_setup_copy_restores_every_binary_and_version() {
      let root = scratch("rollback");
      let dir = root.join("app");
      let old = Payload { launcher: b"original", loader: b"old", version: "stable" };
      install(&dir, &old, &setup_exe(&root)).unwrap();
      assert!(install(&dir, &payload(), &root.join("missing")).is_err());
      assert_eq!(fs::read(dir.join(LOADER)).unwrap(), b"old");
      assert_eq!(fs::read(dir.join(halocord_paths::LAUNCHER)).unwrap(), b"original");
      assert_eq!(installed(&dir).as_deref(), Some("stable"));
      assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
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
      let empty = Payload { launcher: b"", loader: b"", version: "" };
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
