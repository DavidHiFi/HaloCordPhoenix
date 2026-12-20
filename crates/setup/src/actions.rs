//! Install, update and uninstall, shared by the window and `--quiet`.

use std::{
   env,
   path::PathBuf,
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
   Payload { launcher: LAUNCHER, loader: LOADER, version: VERSION }
}

/// The HaloCord Phoenix build inside this Setup.
pub fn version() -> &'static str {
   if VERSION.is_empty() { concat!("v", env!("CARGO_PKG_VERSION")) } else { VERSION }
}

/// `%LOCALAPPDATA%\HaloCordPhoenix`.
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

pub fn run(task: Task) -> Result<String, String> {
   run_checked(task, None)
}

// A published build has an identifiable version. A damaged stamp can be
// repaired from its own installed Setup, where the file transaction put it.
pub fn can_repair(installed: Option<&str>) -> bool {
   installed.is_none_or(|build| build == VERSION || (
      !crate::updates::published(build)
         && env::current_exe().is_ok_and(|exe| files::same_file(&exe, &folder().join(files::SETUP)))
   ))
}

pub fn run_checked(task: Task, shown: Option<Option<&str>>) -> Result<String, String> {
   // Serialize Setup processes, including installs from the in-client banner.
   // An open handle is released on a crash as well as normal exit.
   use std::os::windows::fs::OpenOptionsExt as _;
   let _lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false)
      .share_mode(0).custom_flags(0x0400_0000) // FILE_FLAG_DELETE_ON_CLOSE
      .open(system::local().map_err(|e| e.to_string())?.join(halocord_paths::SETUP_LOCK))
      .map_err(|_| "Wait for other installers or client launches to finish and try again.")?;
   if let Ok(expected) = env::var("HALOCORD_UPDATE_FROM")
      && installed().as_ref() != Some(&expected)
   {
      return Err("HaloCord changed while the update was downloading. Check again.".into());
   }
   if env::var_os("HALOCORD_EXPECT_EMPTY").is_some() && installed().is_some() {
      return Err("HaloCord was installed during the download. Check the version in Manage.".into());
   }
   if let Some(previous) = shown {
      if installed().as_deref() != previous {
         return Err("The installed build changed while Setup was open. Check the version in Manage before trying again.".into());
      }
      if task == Task::Install && !can_repair(previous) {
         return Err("Use the Setup file for the installed build to repair it, or choose Updates to switch builds.".into());
      }
   }
   match task {
      Task::Install => install(),
      Task::Uninstall => uninstall(),
   }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Launch {
   Window,
   Hidden,
   Pending,
   Occupied,
   NoWindow,
   Failed,
}

use halocord_paths::second_client::{begin_setup_open, main_window_state, ClientState};

fn launch_status(success: Option<bool>, window: ClientState, elapsed: bool) -> Option<Launch> {
   match window {
      ClientState::Open => Some(Launch::Window),
      ClientState::Hidden | ClientState::Minimized => Some(Launch::Hidden),
      ClientState::Unavailable if elapsed => Some(Launch::Occupied),
      ClientState::Closed if success == Some(false) => Some(Launch::Failed),
      ClientState::Closed if elapsed && success.is_some() => Some(Launch::NoWindow),
      _ if elapsed => Some(Launch::Pending),
      _ => None,
   }
}

pub fn open(allow_start: bool, show: bool) -> Launch {
   use std::time::{Duration, Instant};
   let Ok(local) = system::local() else { return Launch::Failed };
   let Ok(_lock) = begin_setup_open(&local) else { return Launch::Pending };
   let Ok(before) = main_window_state(&local, show) else { return Launch::Failed };
   let mut child = if allow_start && before == ClientState::Closed {
      let Ok(child) = system::open(&folder()) else { return Launch::Failed };
      Some(child)
   } else {
      if let Some(result) = launch_status(Some(true), before, !show) {
         return result;
      }
      None
   };
   let started = Instant::now();
   loop {
      let success = match child.as_mut().map(std::process::Child::try_wait) {
         Some(Ok(status)) => status.map(|s| s.success()),
         Some(Err(_)) => return Launch::Pending,
         None => Some(true),
      };
      let state = main_window_state(&local, false).unwrap_or(ClientState::Starting);
      let limit = if show { 4 } else { 60 };
      let elapsed = started.elapsed() >= Duration::from_secs(limit);
      if let Some(result) = launch_status(success, state, elapsed) {
         return result;
      }
      std::thread::sleep(Duration::from_secs(1));
   }
}

#[cfg(test)]
mod launch_tests {
   use super::*;

   #[test]
   fn an_old_window_cannot_reinstall_its_payload_over_a_different_release() {
      assert!(can_repair(None));
      assert!(can_repair(Some(VERSION)));
      for version in ["2026.12.19.1811-abcdef123456", "2026.12.20.0815-cdef12345678-pre.88"] {
         assert!(crate::updates::published(version));
         if VERSION != version {
            assert!(!can_repair(Some(version)));
         }
      }
   }

   #[test]
   fn launch_requires_a_visible_window_and_never_retries_a_running_launcher() {
      use ClientState::*;
      assert_eq!(launch_status(None, Closed, false), None);
      assert_eq!(launch_status(Some(true), Closed, false), None);
      assert_eq!(launch_status(Some(false), Closed, false), Some(Launch::Failed));
      assert_eq!(launch_status(Some(true), Closed, true), Some(Launch::NoWindow));
      assert_eq!(launch_status(None, Closed, true), Some(Launch::Pending));
      assert_eq!(launch_status(Some(true), Starting, true), Some(Launch::Pending));
      assert_eq!(launch_status(Some(true), Unavailable, true), Some(Launch::Occupied));
      assert_eq!(launch_status(Some(true), Hidden, false), Some(Launch::Hidden));
      assert_eq!(launch_status(Some(true), Minimized, true), Some(Launch::Hidden));
      assert_eq!(launch_status(Some(true), Open, false), Some(Launch::Window));
   }
}

fn install() -> Result<String, String> {
   let local = system::local().map_err(|err| err.to_string())?;
   let dir = halocord_paths::home(&local);
   let me = env::current_exe().map_err(|err| format!("Setup couldn't find itself: {err}"))?;
   if payload().is_empty() {
      return Err("This copy of Setup is incomplete. Download the Windows release again.".into());
   }
   crate::discord::ensure(&local, LAUNCHER)?;
   files::install(&dir, &payload(), &me).map_err(|err| {
      format!("Couldn't put the files in {}: {err}\n\nClose Discord and try again.", dir.display())
   })?;
   // The launcher moves Sunbird's folder across, then makes the Start menu
   // and Desktop shortcuts. It exits 2 when the shortcuts fail.
   let shortcuts = match system::run_launcher(&dir, &["--shortcuts"]) {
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
   Ok("HaloCord is removed. Discord, your login, plugins and settings are still in place."
      .into())
}
