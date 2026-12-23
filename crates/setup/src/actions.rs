//! Install, update and uninstall, shared by the window and `--quiet`.

use std::{
   env,
   ffi::OsStr,
   path::{
      Path,
      PathBuf,
   },
   sync::Mutex,
};

use crate::{
   files::{
      self,
      Payload,
   },
   system,
};

static LAUNCHER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/HaloCordPhoenix.exe"));
static LOADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/phoenix.dll"));
static PLUGINS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plugins.pack"));
static VERSION: &str = include_str!(concat!(env!("OUT_DIR"), "/version.txt"));

/// Setup's own copy and its folder, deleted once this process exits.
static DELETE_ON_EXIT: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// Runs last: cleans up what this process couldn't delete while it ran.
pub fn finish(cleanup_self: bool) {
   if let Some((me, dir)) = DELETE_ON_EXIT.lock().ok().and_then(|mut later| later.take()) {
      system::delete_after_exit(&me, Some(&dir));
   } else if cleanup_self {
      system::delete_self_later();
   }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
   Install,
   Uninstall,
}

const fn payload() -> Payload<'static> {
   Payload { launcher: LAUNCHER, loader: LOADER, plugins: PLUGINS, version: VERSION }
}

/// The HaloCord Phoenix build inside this Setup.
pub fn version() -> &'static str {
   if VERSION.is_empty() { concat!("v", env!("CARGO_PKG_VERSION")) } else { VERSION }
}

/// The install folder: `%LOCALAPPDATA%\HaloCordPhoenix` or the chosen one.
pub fn folder() -> PathBuf {
   system::local().map_or_else(|_| PathBuf::from(halocord_paths::HOME), |local| halocord_paths::home(&local))
}

/// The installed version, or `None` when nothing is installed.
pub fn installed() -> Option<String> {
   files::installed(&folder())
}

pub fn intact() -> bool {
   payload().matches(&folder())
}

/// Whether the install folder is somewhere other than the default.
pub fn custom_folder() -> bool {
   system::local().is_ok_and(|local| folder() != halocord_paths::default_home(&local))
}

/// `target` is a newly chosen install folder, which only installing uses.
pub fn run(task: Task, target: Option<&Path>) -> Result<String, String> {
   // Serialize Setup processes, including installs from the in-client banner.
   // An open handle is released on a crash as well as normal exit.
   use std::os::windows::fs::OpenOptionsExt as _;
   let _lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false)
      .share_mode(0).custom_flags(0x0400_0000) // FILE_FLAG_DELETE_ON_CLOSE
      .open(system::local().map_err(|e| e.to_string())?.join("HaloCordPhoenix-Setup.lock"))
      .map_err(|_| "Setup needs exclusive access. Close other installers and try again.")?;
   if let Ok(expected) = env::var("HALOCORD_UPDATE_FROM")
      && installed().as_ref() != Some(&expected)
   {
      return Err("HaloCord changed while the update was downloading. Check again.".into());
   }
   match task {
      Task::Install => install(target),
      Task::Uninstall => uninstall(),
   }
}

pub fn open() -> std::io::Result<()> {
   system::open(&folder())
}

fn install(target: Option<&Path>) -> Result<String, String> {
   let local = system::local().map_err(|err| err.to_string())?;
   let old = halocord_paths::home(&local);
   let dir = target.filter(|dir| !files::same_folder(dir, &old)).map_or_else(|| old.clone(), Path::to_path_buf);
   let moving = dir != old;
   let me = env::current_exe().map_err(|err| format!("Setup couldn't find itself: {err}"))?;
   // Refuse an unsuitable folder before anything is downloaded.
   if moving {
      files::usable(&dir, &old)?;
   }
   if payload().is_empty() {
      return Err("This copy of Setup is incomplete. Download the Windows release again.".into());
   }
   crate::discord::ensure(&local, LAUNCHER)?;
   // Puts a moved install back where it was, so a failed move changes nothing.
   let undo = || {
      if moving && files::relocate(&dir, &old).is_ok() {
         let _ = halocord_paths::choose(&local, &old);
      }
   };
   if moving {
      files::relocate(&old, &dir)?;
      if let Err(err) = halocord_paths::choose(&local, &dir) {
         undo();
         return Err(format!("Couldn't remember {}: {err}", dir.display()));
      }
   }
   if let Err(err) = files::install(&dir, &payload(), &me) {
      undo();
      return Err(format!(
         "Couldn't put the files in {}: {err}\n\nClose Discord and try again.",
         dir.display()
      ));
   }
   // The launcher moves Sunbird's folder across, then makes the Start menu
   // and Desktop shortcuts. It exits 2 when the shortcuts fail. `--from`
   // repoints what still starts the launcher in the folder just left.
   let mut args = vec![OsStr::new("--shortcuts")];
   if moving {
      args.extend([OsStr::new("--from"), old.as_os_str()]);
   }
   let shortcuts = match system::run_launcher(&dir, &args) {
      Ok(0) => None,
      Ok(code) => Some(format!("the launcher exited with code {code}")),
      Err(err) => Some(err.to_string()),
   };
   let entry = system::entry(&dir, VERSION, files::size_kib(&dir));
   let apps = system::write_entry(system::UNINSTALL_KEY, &entry).err();
   let mut message = format!(
      "Installed {}.\n\nOpen HaloCord from Start. Your regular Discord shortcut still opens Discord.",
      version()
   );
   if let Some(err) = shortcuts {
      message = format!("The files are in place, but the shortcuts weren't made ({err}). Try again.");
      return Err(message);
   }
   if let Some(err) = apps {
      message.push_str(&format!("\n\nIt isn't listed in Settings > Apps ({err}). Uninstall it from this Setup."));
   }
   Ok(message)
}

fn uninstall() -> Result<String, String> {
   let local = system::local().map_err(|err| err.to_string())?;
   let dir = halocord_paths::home(&local);
   // Use the clean bundled launcher even when repairing a damaged install.
   // Older launchers recursively removed the entire folder.
   if payload().is_empty() { return Err("Download a complete copy of Setup to remove HaloCord.".into()); }
   crate::discord::with_launcher(&local, LAUNCHER, |work| {
      match system::run_launcher(work, &["--uninstall", "--quiet"]) {
         Ok(0) => Ok(()),
         _ => Err("Could not remove HaloCord shortcuts. Close Discord and try again.".into()),
      }
   })?;
   let mut left = files::remove(&dir);
   // The installed Setup, run from the Apps list without --uninstall, can't
   // delete itself while it runs: it goes a moment after this window closes.
   if let Ok(me) = env::current_exe()
      && files::inside(&me, &dir)
   {
      left.retain(|path| !files::same_file(path, &me));
      if let Ok(mut later) = DELETE_ON_EXIT.lock() {
         *later = Some((me, dir.clone()));
      }
   }
   if !left.is_empty() {
      let names: Vec<String> =
         left.iter().take(3).map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
      return Err(format!(
         "Discord is still using {}. Close Discord, then uninstall again.",
         names.join(", ")
      ));
   }
   system::delete_entry(system::UNINSTALL_KEY)
      .map_err(|err| format!("The files are gone, but the Settings > Apps entry stayed ({err})."))?;
   // A chosen folder that still holds personal files stays remembered, so
   // installing again goes back to them. An emptied one is forgotten.
   if !dir.exists() {
      let _ = halocord_paths::choose(&local, &halocord_paths::default_home(&local));
   }
   Ok("HaloCord is removed. Discord, your login, plugins and settings are still in place."
      .into())
}
