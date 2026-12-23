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
//! the old folder, so a copy that fails halfway loses nothing and never stops
//! Discord starting: the next start copies only what is still missing. Each
//! file lands under a temporary name and is renamed into place once whole, so
//! a copy cut off mid-file never leaves a truncated settings file behind.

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

#[cfg(windows)]
pub mod second_client;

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
/// The launcher's file name in [`LEGACY_HOME`].
pub const LEGACY_LAUNCHER: &str = "sunbird.exe";
/// Written into a new folder once everything from the old one is in it.
pub const MARKER: &str = "moved-from-sunbird.txt";
/// The suffix of a file still being copied.
const PARTIAL: &str = ".hcp-partial";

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

/// The file beside the default install folder that names the chosen one.
pub const CHOICE: &str = "HaloCordPhoenix.folder";

/// The install folder: `%LOCALAPPDATA%\HaloCordPhoenix`, or the one chosen in
/// Setup.
#[must_use]
pub fn home(local: &Path) -> PathBuf {
   chosen(local).unwrap_or_else(|| default_home(local))
}

/// `%LOCALAPPDATA%\HaloCordPhoenix`.
#[must_use]
pub fn default_home(local: &Path) -> PathBuf {
   local.join(HOME)
}

/// Uninstalling deletes the install folder, so [`CHOICE`] is only followed
/// when it names a full path to a folder called [`HOME`].
fn chosen(local: &Path) -> Option<PathBuf> {
   let text = fs::read_to_string(local.join(CHOICE)).ok()?;
   let dir = PathBuf::from(text.trim_start_matches('\u{feff}').trim());
   (dir.is_absolute() && is_home_name(&dir)).then_some(dir)
}

fn is_home_name(dir: &Path) -> bool {
   dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case(HOME))
}

/// The install folder for a folder the user picked: a [`HOME`] folder inside
/// it, or the pick itself when it is already called that.
#[must_use]
pub fn folder_in(picked: &Path) -> PathBuf {
   if is_home_name(picked) { picked.to_path_buf() } else { picked.join(HOME) }
}

/// Remembers `dir` as the install folder. The default one needs no file.
pub fn choose(local: &Path, dir: &Path) -> io::Result<()> {
   let file = local.join(CHOICE);
   if dir == default_home(local) {
      return match fs::remove_file(file) {
         Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
         _ => Ok(()),
      };
   }
   match dir.to_str() {
      Some(text) if dir.is_absolute() && is_home_name(dir) => {
         fs::create_dir_all(local)?;
         fs::write(file, text)
      },
      _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "that folder can't be used")),
   }
}

/// `%LOCALAPPDATA%\Sunbird`.
#[must_use]
pub fn legacy_home(local: &Path) -> PathBuf {
   local.join(LEGACY_HOME)
}

/// The installed launcher, `%LOCALAPPDATA%\HaloCordPhoenix\HaloCordPhoenix.exe`.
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
   if new.join(MARKER).is_file() || !old.is_dir() {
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

/// Copies everything in `old` that `new` lacks and `skip` keeps, then marks
/// `new` finished. Files already in `new` win.
///
/// An error leaves `new` without
/// the marker, so [`data_dir`] keeps naming `old` and the next call carries on.
pub fn move_dir(
   old: &Path,
   new: &Path,
   skip: fn(&str) -> bool,
   copy: impl Fn(&Path, &Path) -> io::Result<u64>,
) -> io::Result<Moved> {
   if new.join(MARKER).is_file() {
      return Ok(Moved::Already);
   }
   if !old.is_dir() {
      return Ok(Moved::Nothing);
   }
   fs::create_dir_all(new)?;
   let copied = merge(old, new, skip, &copy)?;
   let stamp = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |since| since.as_secs());
   let note = format!(
      "HaloCord Phoenix copied {} here from {} (unix time {stamp}).\r\nThe old folder is kept \
       as a backup and can be deleted once HaloCord Phoenix works.\r\n",
      if copied == 1 { "1 file".to_owned() } else { format!("{copied} files") },
      old.display(),
   );
   let fresh = new.join(format!("{MARKER}{PARTIAL}"));
   fs::write(&fresh, note)?;
   fs::rename(&fresh, new.join(MARKER))?;
   Ok(Moved::Copied(copied))
}

/// Copies `old` into `new` entry by entry. Every entry is tried, so one bad
/// file still lets the rest across, and the first error is returned at the end.
fn merge(
   old: &Path,
   new: &Path,
   skip: fn(&str) -> bool,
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
         let kind = entry.file_type()?;
         if kind.is_dir() {
            fs::create_dir_all(&to)?;
            // Backups are only skipped at the top, where people leave them.
            merge(&from, &to, |name| name.ends_with(PARTIAL), copy)
         } else if to.exists() {
            Ok(0)
         } else {
            copy_whole(&from, &to, copy).map(|()| 1)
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

/// Copies `from` to `to` through a temporary name, so `to` only ever appears
/// whole.
fn copy_whole(
   from: &Path,
   to: &Path,
   copy: &impl Fn(&Path, &Path) -> io::Result<u64>,
) -> io::Result<()> {
   let mut partial = to.as_os_str().to_owned();
   partial.push(format!(".{}{PARTIAL}", std::process::id()));
   let partial = PathBuf::from(partial);
   let done = copy(from, &partial).and_then(|_| {
      // Another start copying at the same time got there first.
      if to.exists() {
         fs::remove_file(&partial)
      } else {
         fs::rename(&partial, to)
      }
   });
   if done.is_err() {
      let _ = fs::remove_file(&partial);
   }
   done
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
         let dir = std::env::temp_dir().join(format!(
            "halocord-paths-{name}-{}",
            std::process::id()
         ));
         let _ = fs::remove_dir_all(&dir);
         fs::create_dir_all(&dir).unwrap();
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
      write(&dir.join("launcher.conf"), "channel=prerelease\nauto_update=false\n");
      write(&dir.join("plugins.json"), r#"{"FakeMute":true}"#);
      write(&dir.join("plugins.json.bak-20261211-0736"), "old");
      write(&dir.join("native.json"), "{}");
      write(&dir.join("plugins/FakeMute/state.json"), r#"{"muted":true}"#);
      write(&dir.join("themes/mocha.css"), ":root{}");
      write(&dir.join("_old/launcher.conf"), "older");
      write(&dir.join("cache/icons/a.png"), "png");
   }

   #[test]
   fn a_chosen_folder_is_remembered_and_forgotten() {
      let scratch = Scratch::new("choice");
      let local = scratch.0.join("local");
      let default = local.join(HOME);
      assert_eq!(home(&local), default);

      let dir = folder_in(&scratch.0.join("games"));
      assert_eq!(dir, scratch.0.join("games").join(HOME));
      assert_eq!(folder_in(&dir), dir, "no HaloCordPhoenix inside another");
      choose(&local, &dir).unwrap();
      assert_eq!(home(&local), dir);
      assert_eq!(launcher(&local), dir.join(LAUNCHER));

      choose(&local, &default).unwrap();
      assert_eq!(home(&local), default);
      assert!(!local.join(CHOICE).exists());
   }

   #[test]
   fn a_folder_uninstall_could_wrongly_delete_is_ignored() {
      let scratch = Scratch::new("unsafe-choice");
      let local = scratch.0.join("local");
      assert!(choose(&local, &scratch.0.join("Documents")).is_err());
      for text in ["", "HaloCordPhoenix", scratch.0.to_str().unwrap()] {
         write(&local.join(CHOICE), text);
         assert_eq!(home(&local), local.join(HOME), "{text:?}");
      }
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
      assert_eq!(read(&new.join("launcher.conf")), "channel=prerelease\nauto_update=false\n");
      assert_eq!(read(&new.join("plugins.json")), r#"{"FakeMute":true}"#);
      assert_eq!(read(&new.join("plugins/FakeMute/state.json")), r#"{"muted":true}"#);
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
      let leftovers: Vec<_> = fs::read_dir(new.join("plugins/FakeMute")).unwrap().collect();
      assert!(leftovers.is_empty(), "{leftovers:?}");

      // The next start copies only the missing file.
      assert_eq!(move_data(&scratch.0).unwrap(), Moved::Copied(1));
      assert_eq!(data_dir(&scratch.0), new);
      assert_eq!(read(&new.join("plugins/FakeMute/state.json")), r#"{"muted":true}"#);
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
      assert_eq!(read(&new.join("launcher.conf")), "channel=prerelease\nauto_update=false\n");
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
      write(&old.join("discord.txt"), r"C:\Users\x\AppData\Local\DiscordPhoenix\app");
      write(&old.join("discord/1.0.9999/app/Discord.exe"), "pinned build");
      // What HaloCordPhoenix-Setup.exe installed.
      write(&new.join(LAUNCHER), "new launcher");
      write(&new.join("phoenix.dll"), "new loader");
      write(&new.join("version.txt"), "2026.12.18.0000-abcdef0-pre.2");

      assert_eq!(move_home(&scratch.0).unwrap(), Moved::Copied(2));
      assert_eq!(read(&new.join("phoenix.dll")), "new loader");
      assert_eq!(read(&new.join("version.txt")), "2026.12.18.0000-abcdef0-pre.2");
      assert_eq!(read(&new.join(LAUNCHER)), "new launcher");
      assert_eq!(
         read(&new.join("discord.txt")),
         r"C:\Users\x\AppData\Local\DiscordPhoenix\app"
      );
      assert_eq!(read(&new.join("discord/1.0.9999/app/Discord.exe")), "pinned build");
      assert!(!new.join("sunbird.exe").exists());
      assert!(!new.join("sunbird.exe.old").exists());
      assert!(!new.join("phoenix.dll.bak-20261214").exists());
      assert!(old.join("sunbird.exe").is_file(), "the old install stays as a backup");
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

   #[test]
   fn backups_are_recognised() {
      for name in ["_old", "plugins.json.bak-20261211-0736", "native.json.bak", "phoenix.dll.old"] {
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
