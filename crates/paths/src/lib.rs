//! Where `HaloCord` Phoenix keeps its files, and the one-time move from the
//! folders it used while it was called Sunbird.
//!
//! - `%LOCALAPPDATA%\HaloCordPhoenix` ([`HOME`]) holds the launcher,
//!   `phoenix.dll`, `version.txt`, `discord.txt` and the staged Discord builds.
//!   It was `%LOCALAPPDATA%\Sunbird`.
//! - `halocord` ([`DATA`]) under Discord Phoenix's data folder holds the
//!   settings, plugins, plugin state and themes. It was `sunbird`. Discord's
//!   own login sits in that parent folder, which nothing here touches.
//!
//! A move copies. The old folder stays as it was, as a backup, and a marker in
//! the new one says the copy finished. Until then [`data_dir`] keeps naming
//! the usable old folder, so a copy that fails halfway loses nothing and never
//! stops Discord starting: the next start copies only what is still missing.
//! Each file is published from a temporary name once whole, so an interrupted
//! copy leaves no truncated settings and a concurrent save can win.

use std::{
   fs,
   io,
   path::{
      Path,
      PathBuf,
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

pub mod panel;
pub mod panel_chord;
#[cfg(windows)] pub mod plugin_receipt;
#[cfg(windows)] pub mod second_client;

/// The install folder under `%LOCALAPPDATA%`.
pub const HOME: &str = "HaloCordPhoenix";
/// What [`HOME`] was called before the rename.
pub const LEGACY_HOME: &str = "Sunbird";
/// The settings folder under Discord Phoenix's data folder.
pub const DATA: &str = "halocord";
/// What [`DATA`] was called before the rename.
pub const LEGACY_DATA: &str = "sunbird";
/// The launcher's file name in [`HOME`].
pub const LAUNCHER: &str = "HaloCordPhoenix.exe";
/// Setup takes exclusive access while replacing program files. Peer launches
/// hold compatible read handles while copying one consistent release.
pub const SETUP_LOCK: &str = "HaloCordPhoenix-Setup.lock";
/// The launcher's file name in [`LEGACY_HOME`].
pub const LEGACY_LAUNCHER: &str = "sunbird.exe";
/// Written into a new folder once everything from the old one is in it.
pub const MARKER: &str = "moved-from-sunbird.txt";
/// The suffix of a file still being copied.
const PARTIAL: &str = ".hcp-partial";
#[cfg(windows)]
const FILE_SHARE_READ_WRITE: u32 = 0x0003;

/// What a move did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
   /// There was no old folder, so there is nothing to move.
   Nothing,
   /// An earlier start finished the move.
   Already,
   /// This call finished it, copying this many files.
   Copied(u64),
}

/// Whether this install may take its loader and launcher from upstream
/// Sunbird's site.
///
/// Off by default. `HaloCordPhoenix-Setup.exe` brings new
/// ones, and Sunbird's would replace this build with theirs.
/// `HALOCORD_UPSTREAM_UPDATES=1` turns it on, and so does `SUNBIRD_SITE`,
/// which points the launcher at a local test site.
#[must_use]
pub fn upstream_updates() -> bool {
   std::env::var_os("HALOCORD_UPSTREAM_UPDATES").is_some_and(|value| value == "1")
      || std::env::var_os("SUNBIRD_SITE").is_some_and(|value| !value.is_empty())
}

/// `%LOCALAPPDATA%\HaloCordPhoenix`.
#[must_use]
pub fn home(local: &Path) -> PathBuf {
   local.join(HOME)
}

/// `%LOCALAPPDATA%\Sunbird`.
#[must_use]
pub fn legacy_home(local: &Path) -> PathBuf {
   local.join(LEGACY_HOME)
}

/// The installed launcher,
/// `%LOCALAPPDATA%\HaloCordPhoenix\HaloCordPhoenix.exe`.
#[must_use]
pub fn launcher(local: &Path) -> PathBuf {
   home(local).join(LAUNCHER)
}

/// The launcher Sunbird installed, `%LOCALAPPDATA%\Sunbird\sunbird.exe`.
#[must_use]
pub fn legacy_launcher(local: &Path) -> PathBuf {
   legacy_home(local).join(LEGACY_LAUNCHER)
}

/// The settings folder to use under `parent`, Discord Phoenix's data folder:
/// `halocord` once it holds everything, else `sunbird` while that still has
/// what has not been moved yet.
#[must_use]
pub fn data_dir(parent: &Path) -> PathBuf {
   let new = parent.join(DATA);
   let old = parent.join(LEGACY_DATA);
   if !directory_guard(&old).is_ok_and(|dir| dir.is_some())
      || (directory_guard(&new).is_ok_and(|dir| dir.is_some())
         && file_guard(&new.join(MARKER)).is_ok_and(|marker| marker.is_some()))
   {
      new
   } else {
      old
   }
}

/// Moves `%LOCALAPPDATA%\Sunbird` into `%LOCALAPPDATA%\HaloCordPhoenix`,
/// leaving out the old launcher and backups. What the installer already put
/// there, like `phoenix.dll`, is kept.
pub fn move_home(local: &Path) -> io::Result<Moved> {
   move_dir(&legacy_home(local), &home(local), skip_in_home, copy_file)
}

/// Moves `sunbird` under `parent`, Discord Phoenix's data folder, into
/// `halocord` beside it.
pub fn move_data(parent: &Path) -> io::Result<Moved> {
   move_dir(
      &parent.join(LEGACY_DATA),
      &parent.join(DATA),
      skip_backup,
      copy_file,
   )
}

/// The old launcher, and the backups [`skip_backup`] leaves out.
fn skip_in_home(name: &str) -> bool {
   let lower = name.to_ascii_lowercase();
   lower.starts_with(LEGACY_LAUNCHER) || skip_backup(name)
}

/// Copies hand-made backups don't need: `_old` folders, `*.bak*` and `*.old`.
/// They stay in the old folder.
fn skip_backup(name: &str) -> bool {
   let lower = name.to_ascii_lowercase();
   lower == "_old"
      || lower.contains(".bak")
      || lower.strip_suffix(".old").is_some()
      || lower.ends_with(PARTIAL)
}

fn copy_file(from: &Path, to: &Path) -> io::Result<u64> {
   fs::copy(from, to)
}

#[cfg(windows)]
type PathGuard = fs::File;
#[cfg(not(windows))]
struct PathGuard;

fn unsafe_entry(path: &Path) -> io::Error {
   io::Error::new(
      io::ErrorKind::InvalidData,
      format!("unsafe migration entry: {}", path.display()),
   )
}

fn plain(metadata: &fs::Metadata) -> bool {
   #[cfg(windows)]
   {
      use std::os::windows::fs::MetadataExt;
      const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
      if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
         return false;
      }
   }
   !metadata.file_type().is_symlink() && (metadata.is_file() || metadata.is_dir())
}

fn plain_metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
   match fs::symlink_metadata(path) {
      Ok(metadata) if plain(&metadata) => Ok(Some(metadata)),
      Ok(_) => Err(unsafe_entry(path)),
      Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
      Err(err) => Err(err),
   }
}

#[cfg(windows)]
fn open_entry(path: &Path, directory: bool) -> io::Result<PathGuard> {
   use std::os::windows::fs::OpenOptionsExt;
   const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
   const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
   // Deny rename and removal until the caller is done with this path.
   let file = fs::OpenOptions::new()
      .read(true)
      .share_mode(FILE_SHARE_READ_WRITE)
      .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
      .open(path)?;
   let metadata = file.metadata()?;
   if !plain(&metadata) || metadata.is_dir() != directory {
      return Err(unsafe_entry(path));
   }
   Ok(file)
}

#[cfg(windows)]
fn has_one_link(file: &fs::File) -> io::Result<bool> {
   use std::{
      ffi::c_void,
      os::windows::io::AsRawHandle,
   };

   // MetadataExt::number_of_links is nightly-only. Query the existing handle.
   #[repr(C)]
   #[derive(Default)]
   struct FileStandardInfo {
      allocation_size: i64,
      end_of_file:     i64,
      number_of_links: u32,
      delete_pending:  u8,
      directory:       u8,
   }
   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn GetFileInformationByHandleEx(
         file: *mut c_void,
         class: i32,
         info: *mut FileStandardInfo,
         size: u32,
      ) -> i32;
   }
   const FILE_STANDARD_INFO_CLASS: i32 = 1;
   let mut info = FileStandardInfo::default();
   // SAFETY: The file handle is live and info is a writable FILE_STANDARD_INFO
   // buffer.
   let ok = unsafe {
      GetFileInformationByHandleEx(
         file.as_raw_handle(),
         FILE_STANDARD_INFO_CLASS,
         &raw mut info,
         u32::try_from(size_of::<FileStandardInfo>()).unwrap(),
      )
   };
   if ok == 0 {
      return Err(io::Error::last_os_error());
   }
   Ok(info.number_of_links == 1)
}

fn file_guard(path: &Path) -> io::Result<Option<PathGuard>> {
   let Some(metadata) = plain_metadata(path)? else {
      return Ok(None);
   };
   if !metadata.is_file() {
      return Err(unsafe_entry(path));
   }
   #[cfg(windows)]
   {
      let file = open_entry(path, false)?;
      if !has_one_link(&file)? {
         return Err(unsafe_entry(path));
      }
      Ok(Some(file))
   }
   #[cfg(not(windows))]
   {
      #[cfg(unix)]
      {
         use std::os::unix::fs::MetadataExt;
         if metadata.nlink() != 1 {
            return Err(unsafe_entry(path));
         }
      }
      Ok(Some(PathGuard))
   }
}

fn directory_guard(path: &Path) -> io::Result<Option<PathGuard>> {
   let Some(metadata) = plain_metadata(path)? else {
      return Ok(None);
   };
   if !metadata.is_dir() {
      return Err(unsafe_entry(path));
   }
   #[cfg(windows)]
   {
      open_entry(path, true).map(Some)
   }
   #[cfg(not(windows))]
   {
      Ok(Some(PathGuard))
   }
}

fn ensure_directory(path: &Path) -> io::Result<PathGuard> {
   if let Some(guard) = directory_guard(path)? {
      return Ok(guard);
   }
   if let Err(err) = fs::create_dir(path)
      && err.kind() != io::ErrorKind::AlreadyExists
   {
      return Err(err);
   }
   directory_guard(path)?.ok_or_else(|| unsafe_entry(path))
}

fn guard_parents(path: &Path, create: bool) -> io::Result<Vec<PathGuard>> {
   let parents: Vec<_> = path
      .ancestors()
      .skip(1)
      .filter(|parent| !parent.as_os_str().is_empty())
      .collect();
   let mut guards = Vec::with_capacity(parents.len());
   for parent in parents.into_iter().rev() {
      if create {
         guards.push(ensure_directory(parent)?);
      } else if let Some(guard) = directory_guard(parent)? {
         guards.push(guard);
      }
   }
   Ok(guards)
}

/// Copies everything in `old` that `new` lacks and `skip` keeps, then marks
/// `new` finished. Plain files already in `new` win. Linked entries and
/// nonregular files are refused on either side.
///
/// An error prevents writing the completion marker, so [`data_dir`] keeps
/// naming a usable `old` and the next call carries on.
pub fn move_dir(
   old: &Path,
   new: &Path,
   skip: fn(&str) -> bool,
   copy: impl Fn(&Path, &Path) -> io::Result<u64>,
) -> io::Result<Moved> {
   let _new_parents = guard_parents(new, false)?;
   let marker = new.join(MARKER);
   if let Some(_new) = directory_guard(new)?
      && file_guard(&marker)?.is_some()
   {
      return Ok(Moved::Already);
   }
   let _old_parents = guard_parents(old, false)?;
   if plain_metadata(old)?.is_none_or(|metadata| !metadata.is_dir()) {
      return Ok(Moved::Nothing);
   }
   let _old = directory_guard(old)?.ok_or_else(|| unsafe_entry(old))?;
   let _new_parents = guard_parents(new, true)?;
   let _new = ensure_directory(new)?;
   let copied = merge(
      old,
      new,
      &|name| name.eq_ignore_ascii_case(MARKER) || skip(name),
      &copy,
   )?;
   let stamp = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |since| since.as_secs());
   let note = format!(
      "HaloCord Phoenix copied {} here from {} (unix time {stamp}).\r\nThe old folder is kept as \
       a backup and can be deleted once HaloCord Phoenix works.\r\n",
      if copied == 1 {
         "1 file".to_owned()
      } else {
         format!("{copied} files")
      },
      old.display(),
   );
   write_whole(&marker, |fresh| fs::write(fresh, note))?;
   Ok(Moved::Copied(copied))
}

/// Copies `old` into `new` entry by entry. Every entry is tried, so one bad
/// file still lets the rest across, and the first error is returned at the end.
fn merge(
   old: &Path,
   new: &Path,
   skip: &dyn Fn(&str) -> bool,
   copy: &impl Fn(&Path, &Path) -> io::Result<u64>,
) -> io::Result<u64> {
   let mut copied = 0;
   let mut first_err = None;
   for entry in fs::read_dir(old)? {
      let result = entry.and_then(|entry| {
         let name = entry.file_name();
         if name.to_str().is_some_and(skip) {
            return Ok(0);
         }
         let from = entry.path();
         let to = new.join(&name);
         let metadata = plain_metadata(&from)?.ok_or_else(|| unsafe_entry(&from))?;
         if metadata.is_dir() {
            let _from = directory_guard(&from)?.ok_or_else(|| unsafe_entry(&from))?;
            let _to = ensure_directory(&to)?;
            // Backups are only skipped at the top, where people leave them.
            merge(&from, &to, &|name| name.ends_with(PARTIAL), copy)
         } else {
            let _from = file_guard(&from)?.ok_or_else(|| unsafe_entry(&from))?;
            if file_guard(&to)?.is_some() {
               return Ok(0);
            }
            write_whole(&to, |partial| copy(&from, partial).map(|_| ())).map(u64::from)
         }
      });
      match result {
         Ok(count) => copied += count,
         Err(err) => {
            first_err.get_or_insert(err);
         },
      }
   }
   first_err.map_or(Ok(copied), Err)
}

/// Reserves a temporary file before writing, so a stale file or link can't
/// redirect a write. Publishes it whole only if `to` is still free.
fn write_whole(to: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<bool> {
   let mut partial = to.as_os_str().to_owned();
   partial.push(format!(".{}{PARTIAL}", std::process::id()));
   let partial = PathBuf::from(partial);
   fs::File::create_new(&partial)?;
   let done = (|| {
      {
         let _partial = file_guard(&partial)?.ok_or_else(|| unsafe_entry(&partial))?;
         write(&partial)?;
         file_guard(&partial)?.ok_or_else(|| unsafe_entry(&partial))?;
      }
      match publish_new(&partial, to) {
         Ok(()) => Ok(true),
         // Accept only a plain file from the concurrent copy or save.
         Err(err) if err.kind() == io::ErrorKind::AlreadyExists && file_guard(to)?.is_some() => {
            Ok(false)
         },
         Err(err) => Err(err),
      }
   })();
   if !matches!(done, Ok(true)) {
      let cleanup = fs::remove_file(&partial);
      if done.is_ok() {
         cleanup?;
      }
   }
   done
}

#[cfg(windows)]
fn publish_new(partial: &Path, to: &Path) -> io::Result<()> {
   use std::os::windows::ffi::OsStrExt;

   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
   }

   // The two names share a guarded parent. Canonicalize it for long paths.
   let parent = to
      .parent()
      .filter(|path| !path.as_os_str().is_empty())
      .unwrap_or_else(|| Path::new("."));
   let parent = fs::canonicalize(parent)?;
   let wide = |path: &Path| -> io::Result<Vec<u16>> {
      let name = path.file_name().ok_or_else(|| unsafe_entry(path))?;
      Ok(parent
         .join(name)
         .as_os_str()
         .encode_wide()
         .chain([0])
         .collect())
   };
   let from = wide(partial)?;
   let to = wide(to)?;
   // SAFETY: Both paths are NUL-terminated and live for the call. No flags
   // means a same-volume rename without replacement or copy fallback.
   if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
      return Err(io::Error::last_os_error());
   }
   Ok(())
}

#[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))]
fn publish_new(partial: &Path, to: &Path) -> io::Result<()> {
   use std::{
      ffi::{
         CString,
         c_char,
         c_int,
         c_uint,
      },
      os::unix::ffi::OsStrExt,
   };

   #[cfg(target_os = "linux")]
   unsafe extern "C" {
      fn renameat2(
         from_dir: c_int,
         from: *const c_char,
         to_dir: c_int,
         to: *const c_char,
         flags: c_uint,
      ) -> c_int;
   }
   #[cfg(target_os = "macos")]
   unsafe extern "C" {
      fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
   }
   let from = CString::new(partial.as_os_str().as_bytes())?;
   let to = CString::new(to.as_os_str().as_bytes())?;
   #[cfg(target_os = "linux")]
   let result = {
      const AT_FDCWD: c_int = -100;
      const RENAME_NOREPLACE: c_uint = 1;
      // SAFETY: Both paths are live C strings. AT_FDCWD accepts relative paths.
      unsafe {
         renameat2(
            AT_FDCWD,
            from.as_ptr(),
            AT_FDCWD,
            to.as_ptr(),
            RENAME_NOREPLACE,
         )
      }
   };
   #[cfg(target_os = "macos")]
   let result = {
      const RENAME_EXCL: c_uint = 4;
      // SAFETY: Both paths are live C strings.
      unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_EXCL) }
   };
   if result != 0 {
      return Err(io::Error::last_os_error());
   }
   Ok(())
}

#[cfg(not(any(
   windows,
   all(target_os = "linux", target_env = "gnu"),
   target_os = "macos"
)))]
fn publish_new(partial: &Path, to: &Path) -> io::Result<()> {
   fs::hard_link(partial, to)?;
   // Only report success after the final file has one link again. Readers
   // refuse a file during this short interval and use the legacy fallback.
   fs::remove_file(partial)
}

#[cfg(test)]
mod tests {
   use std::{
      cell::Cell,
      fs,
      io,
      path::{
         Path,
         PathBuf,
      },
   };

   use super::*;

   /// A fresh folder under the system temp folder, removed on drop.
   struct Scratch(PathBuf);

   impl Scratch {
      fn new(name: &str) -> Self {
         let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
         let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "halocord-paths-{name}-{}-{time}",
            std::process::id()
         ));
         fs::create_dir(&dir).unwrap();
         Self(dir)
      }
   }

   impl Drop for Scratch {
      fn drop(&mut self) {
         let _ = fs::remove_dir_all(&self.0);
      }
   }

   fn write(path: &Path, text: &str) {
      fs::create_dir_all(path.parent().unwrap()).unwrap();
      fs::write(path, text).unwrap();
   }

   fn read(path: &Path) -> String {
      fs::read_to_string(path).unwrap()
   }

   /// What a Sunbird data folder holds, as the owner's does.
   fn sunbird_data(dir: &Path) {
      write(
         &dir.join("launcher.conf"),
         "channel=prerelease\nauto_update=false\n",
      );
      write(&dir.join("plugins.json"), r#"{"FakeMute":true}"#);
      write(&dir.join("plugins.json.bak-20261211-0736"), "old");
      write(&dir.join("native.json"), "{}");
      write(
         &dir.join("plugins/FakeMute/state.json"),
         r#"{"muted":true}"#,
      );
      write(&dir.join("themes/mocha.css"), ":root{}");
      write(&dir.join("_old/launcher.conf"), "older");
      write(&dir.join("cache/icons/a.png"), "png");
   }

   #[test]
   fn a_fresh_install_has_nothing_to_move() {
      let scratch = Scratch::new("fresh");
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Nothing);
      assert_eq!(data_dir(&scratch.0), scratch.0.join(DATA));
      assert!(!scratch.0.join(DATA).exists());
   }

   #[test]
   fn moves_every_setting_plugin_and_theme() {
      let scratch = Scratch::new("data");
      let old = scratch.0.join(LEGACY_DATA);
      sunbird_data(&old);
      // Discord's login beside it.
      write(&scratch.0.join("accounts.json"), "login");

      assert_eq!(data_dir(&scratch.0), old, "not moved yet");
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Copied(6));
      let new = scratch.0.join(DATA);
      assert_eq!(data_dir(&scratch.0), new);
      assert_eq!(
         read(&new.join("launcher.conf")),
         "channel=prerelease\nauto_update=false\n"
      );
      assert_eq!(read(&new.join("plugins.json")), r#"{"FakeMute":true}"#);
      assert_eq!(
         read(&new.join("plugins/FakeMute/state.json")),
         r#"{"muted":true}"#
      );
      assert_eq!(read(&new.join("themes/mocha.css")), ":root{}");
      assert_eq!(read(&new.join("cache/icons/a.png")), "png");
      assert!(new.join(MARKER).is_file());
      // Backups stay behind, the old folder stays whole, the login untouched.
      assert!(!new.join("plugins.json.bak-20261211-0736").exists());
      assert!(!new.join("_old").exists());
      assert_eq!(read(&old.join("plugins.json")), r#"{"FakeMute":true}"#);
      assert!(old.join("_old/launcher.conf").is_file());
      assert_eq!(read(&scratch.0.join("accounts.json")), "login");

      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Already);
   }

   #[test]
   fn a_half_failed_move_keeps_the_old_folder_until_it_finishes() {
      let scratch = Scratch::new("half");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      sunbird_data(&old);
      write(&old.join(MARKER), "stale marker");

      // The plugin's state file fails to copy, as a locked file would.
      let failing = |from: &Path, to: &Path| {
         if from.ends_with("state.json") {
            fs::write(to, "{\"mut")?;
            return Err(io::Error::other("locked"));
         }
         fs::copy(from, to)
      };
      let err = move_dir(&old, &new, skip_backup, failing).unwrap_err();
      assert_eq!(err.to_string(), "locked");
      // Everything else got across, but nothing is used from it yet.
      assert_eq!(read(&new.join("plugins.json")), r#"{"FakeMute":true}"#);
      assert!(!new.join(MARKER).exists());
      assert_eq!(data_dir(&scratch.0), old);
      // No truncated state file, and no partial copy left behind.
      assert!(!new.join("plugins/FakeMute/state.json").exists());
      let leftovers: Vec<_> = fs::read_dir(new.join("plugins/FakeMute"))
         .unwrap()
         .collect();
      assert!(leftovers.is_empty(), "{leftovers:?}");

      // The next start copies only the missing file.
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Copied(1));
      assert_eq!(data_dir(&scratch.0), new);
      assert_eq!(
         read(&new.join("plugins/FakeMute/state.json")),
         r#"{"muted":true}"#
      );
   }

   #[test]
   fn a_move_cut_off_mid_file_leaves_no_truncated_file() {
      let scratch = Scratch::new("cutoff");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      sunbird_data(&old);
      // A start killed mid-copy left a partial file behind.
      write(&new.join("launcher.conf.1234.hcp-partial"), "chan");

      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Copied(6));
      assert_eq!(
         read(&new.join("launcher.conf")),
         "channel=prerelease\nauto_update=false\n"
      );
   }

   #[test]
   fn files_already_in_the_new_folder_win() {
      let scratch = Scratch::new("home");
      let old = legacy_home(&scratch.0);
      let new = home(&scratch.0);
      write(&old.join("sunbird.exe"), "old launcher");
      write(&old.join("sunbird.exe.old"), "older launcher");
      write(&old.join("phoenix.dll"), "old loader");
      write(&old.join("phoenix.dll.bak-20261214"), "backup");
      write(&old.join("version.txt"), "2026.12.14.1351-3317fb429-pre.1");
      write(
         &old.join("discord.txt"),
         r"C:\Users\x\AppData\Local\DiscordPhoenix\app",
      );
      write(
         &old.join("discord/1.0.9999/app/Discord.exe"),
         "pinned build",
      );
      // What HaloCordPhoenix-Setup.exe installed.
      write(&new.join(LAUNCHER), "new launcher");
      write(&new.join("phoenix.dll"), "new loader");
      write(&new.join("version.txt"), "2026.12.18.0000-abcdef0-pre.2");

      assert_eq!(move_home(&scratch.0).unwrap(), Moved::Copied(2));
      assert_eq!(read(&new.join("phoenix.dll")), "new loader");
      assert_eq!(
         read(&new.join("version.txt")),
         "2026.12.18.0000-abcdef0-pre.2"
      );
      assert_eq!(read(&new.join(LAUNCHER)), "new launcher");
      assert_eq!(
         read(&new.join("discord.txt")),
         r"C:\Users\x\AppData\Local\DiscordPhoenix\app"
      );
      assert_eq!(
         read(&new.join("discord/1.0.9999/app/Discord.exe")),
         "pinned build"
      );
      assert!(!new.join("sunbird.exe").exists());
      assert!(!new.join("sunbird.exe.old").exists());
      assert!(!new.join("phoenix.dll.bak-20261214").exists());
      assert!(
         old.join("sunbird.exe").is_file(),
         "the old install stays as a backup"
      );
   }

   #[test]
   fn only_one_concurrent_publish_wins() {
      use std::{
         sync::Barrier,
         thread,
      };

      let scratch = Scratch::new("publish-race");
      let first = scratch.0.join("first.partial");
      let second = scratch.0.join("second.partial");
      let destination = scratch.0.join("settings.json");
      write(&first, "first settings");
      write(&second, "second settings");
      let start = Barrier::new(2);

      let results = thread::scope(|scope| {
         let publishing = scope.spawn(|| {
            start.wait();
            publish_new(&first, &destination)
         });
         start.wait();
         let second_result = publish_new(&second, &destination);
         (publishing.join().unwrap(), second_result)
      });
      let (winner, loser, settings) = match results {
         (Ok(()), Err(err)) => {
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            (&first, &second, "first settings")
         },
         (Err(err), Ok(())) => {
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            (&second, &first, "second settings")
         },
         outcomes => panic!("expected exactly one publication: {outcomes:?}"),
      };
      assert!(!winner.exists());
      assert!(loser.is_file());
      assert_eq!(read(&destination), settings);
      assert!(file_guard(&destination).unwrap().is_some());
   }

   #[test]
   fn a_save_during_migration_wins_and_the_partial_is_removed() {
      let scratch = Scratch::new("concurrent-save");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      let destination = new.join("plugins.json");
      write(&old.join("plugins.json"), "legacy settings");

      let copy = |from: &Path, partial: &Path| {
         let copied = fs::copy(from, partial)?;
         fs::write(&destination, "saved settings")?;
         Ok(copied)
      };
      assert_eq!(
         move_dir(&old, &new, skip_backup, copy).unwrap(),
         Moved::Copied(0)
      );
      assert_eq!(read(&destination), "saved settings");
      assert_eq!(data_dir(&scratch.0), new);
      assert_eq!(fs::read_dir(&new).unwrap().count(), 2);
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn a_link_arriving_during_migration_keeps_the_legacy_fallback() {
      let scratch = Scratch::new("concurrent-linked-destination");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      let destination = new.join("plugins.json");
      let outside = scratch.0.join("outside.txt");
      write(&outside, "outside");
      write(&old.join("plugins.json"), "legacy settings");

      let copy = |from: &Path, partial: &Path| {
         let copied = fs::copy(from, partial)?;
         fs::hard_link(&outside, &destination)?;
         Ok(copied)
      };
      assert_eq!(
         move_dir(&old, &new, skip_backup, copy).unwrap_err().kind(),
         io::ErrorKind::InvalidData
      );
      assert_eq!(read(&destination), "outside");
      assert_eq!(read(&outside), "outside");
      assert_eq!(data_dir(&scratch.0), old);
      assert_eq!(fs::read_dir(&new).unwrap().count(), 1);
   }

   #[test]
   fn an_unreadable_old_folder_is_an_error_not_a_crash() {
      let scratch = Scratch::new("file");
      // A file where the folder should be.
      write(&scratch.0.join(LEGACY_DATA), "not a folder");
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Nothing);
      assert_eq!(data_dir(&scratch.0), scratch.0.join(DATA));

      // A new folder that can't be made.
      let other = Scratch::new("blocked");
      sunbird_data(&other.0.join(LEGACY_DATA));
      write(&other.0.join(DATA), "a file in the way");
      assert!(move_data(&other.0).is_err());
      assert_eq!(data_dir(&other.0), other.0.join(LEGACY_DATA));
   }

   #[test]
   fn every_entry_is_tried_after_one_fails() {
      let scratch = Scratch::new("every");
      let old = scratch.0.join("old");
      let new = scratch.0.join("new");
      for name in ["a", "b", "c", "d"] {
         write(&old.join(name), name);
      }
      let tries = Cell::new(0);
      let failing = |from: &Path, to: &Path| {
         tries.set(tries.get() + 1);
         if from.ends_with("b") {
            return Err(io::Error::other("busy"));
         }
         fs::copy(from, to)
      };
      assert!(move_dir(&old, &new, skip_backup, failing).is_err());
      assert_eq!(tries.get(), 4);
      for name in ["a", "c", "d"] {
         assert_eq!(read(&new.join(name)), name);
      }
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn a_linked_source_is_refused_before_copy_and_safe_settings_survive() {
      let scratch = Scratch::new("linked-source");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      let outside = scratch.0.join("outside.txt");
      write(&outside, "outside");
      write(&old.join("launcher.conf"), "keep me");
      let linked = old.join("plugins.json");
      fs::hard_link(&outside, &linked).unwrap();
      write(&old.join("native.json"), "old settings");
      write(&new.join("native.json"), "new settings");
      let copy = |from: &Path, to: &Path| {
         assert_ne!(from, linked);
         fs::copy(from, to)
      };

      assert_eq!(
         move_dir(&old, &new, skip_backup, copy).unwrap_err().kind(),
         io::ErrorKind::InvalidData
      );
      assert_eq!(read(&outside), "outside");
      assert_eq!(read(&old.join("launcher.conf")), "keep me");
      assert_eq!(read(&new.join("launcher.conf")), "keep me");
      assert!(!new.join("plugins.json").exists());
      assert!(!new.join(MARKER).exists());
      assert_eq!(data_dir(&scratch.0), old);

      fs::remove_file(linked).unwrap();
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Copied(0));
      assert_eq!(read(&new.join("native.json")), "new settings");
      assert_eq!(data_dir(&scratch.0), new);
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn refuses_file_symlinks_without_following_their_targets() {
      #[cfg(unix)] use std::os::unix::fs::symlink as link_file;
      #[cfg(windows)]
      use std::os::windows::fs::symlink_file as link_file;

      let scratch = Scratch::new("symlinks");
      let old = scratch.0.join(LEGACY_DATA);
      let new = scratch.0.join(DATA);
      let outside = scratch.0.join("outside.txt");
      write(&outside, "outside");
      write(&old.join("native.json"), "settings");
      let source = old.join("plugins.json");
      let result = link_file(&outside, &source);
      #[cfg(windows)]
      if result
         .as_ref()
         .is_err_and(|err| err.raw_os_error() == Some(1314))
      {
         eprintln!("File symlinks require Windows Developer Mode or symlink privilege");
         return;
      }
      result.unwrap();
      assert_eq!(
         move_data(&scratch.0).unwrap_err().kind(),
         io::ErrorKind::InvalidData
      );
      assert!(!new.join("plugins.json").exists());
      fs::remove_file(source).unwrap();

      let absent = scratch.0.join("absent.txt");
      let destination = new.join("plugins.json");
      write(&old.join("plugins.json"), "legacy settings");
      link_file(&absent, &destination).unwrap();
      assert_eq!(
         move_data(&scratch.0).unwrap_err().kind(),
         io::ErrorKind::InvalidData
      );
      assert!(!absent.exists());
      assert!(!new.join(MARKER).exists());
      assert_eq!(data_dir(&scratch.0), old);
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn linked_destinations_never_count_as_finished_or_get_overwritten() {
      for name in [
         "plugins.json",
         MARKER,
         &format!("plugins.json.{}{PARTIAL}", std::process::id()),
         &format!("{MARKER}.{}{PARTIAL}", std::process::id()),
      ] {
         let scratch = Scratch::new("linked-destination");
         let old = scratch.0.join(LEGACY_DATA);
         let new = scratch.0.join(DATA);
         let outside = scratch.0.join("outside.txt");
         write(&outside, "outside");
         write(&old.join("plugins.json"), "legacy settings");
         fs::create_dir(&new).unwrap();
         let linked = new.join(name);
         fs::hard_link(&outside, &linked).unwrap();

         assert!(move_data(&scratch.0).is_err(), "{name}");
         assert_eq!(read(&linked), "outside");
         assert_eq!(read(&outside), "outside");
         assert_eq!(read(&old.join("plugins.json")), "legacy settings");
         assert_eq!(data_dir(&scratch.0), old);
         fs::remove_file(linked).unwrap();
         assert!(matches!(move_data(&scratch.0).unwrap(), Moved::Copied(_)));
         assert_eq!(read(&new.join("plugins.json")), "legacy settings");
      }
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn migration_rejects_linked_directories_at_each_level() {
      #[cfg(unix)] use std::os::unix::fs::symlink as link_dir;
      #[cfg(windows)]
      fn link_dir(target: &Path, link: &Path) -> io::Result<()> {
         use std::os::windows::process::CommandExt;
         // Junctions are reparse points and need no symlink privilege.
         let link = link.to_string_lossy();
         let target = target.to_string_lossy();
         let output = std::process::Command::new("powershell.exe")
            .args([
               "-NoProfile",
               "-NonInteractive",
               "-Command",
               "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path \
                $env:HC_TEST_LINK -Target $env:HC_TEST_TARGET | Out-Null",
            ])
            .env("HC_TEST_LINK", link.strip_prefix(r"\\?\").unwrap_or(&link))
            .env(
               "HC_TEST_TARGET",
               target.strip_prefix(r"\\?\").unwrap_or(&target),
            )
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()?;
         if output.status.success() {
            Ok(())
         } else {
            Err(io::Error::other(
               String::from_utf8_lossy(&output.stderr).into_owned(),
            ))
         }
      }

      for name in ["old-root", "old-nested", "new-root", "new-nested", "parent"] {
         let scratch = Scratch::new(name);
         let old = scratch.0.join(LEGACY_DATA);
         let new = scratch.0.join(DATA);
         let outside = scratch.0.join("outside");
         write(&outside.join("state.json"), "outside");
         write(&outside.join(LEGACY_DATA).join("plugins.json"), "outside");
         let link = match name {
            "old-root" => old.clone(),
            "old-nested" => old.join("plugins"),
            "new-root" => new.clone(),
            "new-nested" => new.join("plugins"),
            _ => scratch.0.join("linked-parent"),
         };
         if name != "old-root" {
            write(&old.join("plugins.json"), "legacy settings");
         }
         if name == "new-nested" {
            write(&old.join("plugins/state.json"), "legacy plugin state");
            fs::create_dir(&new).unwrap();
         }
         link_dir(&outside, &link).unwrap();
         let parent = if name == "parent" { &link } else { &scratch.0 };

         assert_eq!(
            move_data(parent).unwrap_err().kind(),
            io::ErrorKind::InvalidData,
            "{name}"
         );
         assert_eq!(read(&outside.join("state.json")), "outside");
         assert!(!outside.join(DATA).exists());
         assert!(!outside.join(MARKER).exists());
         assert!(!new.join(MARKER).exists());
         if name != "parent" {
            assert_eq!(data_dir(parent), if name == "old-root" { new } else { old });
         }
      }
   }

   #[test]
   fn backups_are_recognised() {
      for name in [
         "_old",
         "plugins.json.bak-20261211-0736",
         "native.json.bak",
         "phoenix.dll.old",
      ] {
         assert!(skip_backup(name), "{name}");
      }
      for name in ["launcher.conf", "plugins", "oldies.json", "backups"] {
         assert!(!skip_backup(name), "{name}");
      }
      assert!(skip_in_home("sunbird.exe"));
      assert!(skip_in_home("Sunbird.exe.12.new"));
      assert!(!skip_in_home("discord.txt"));
   }
}
