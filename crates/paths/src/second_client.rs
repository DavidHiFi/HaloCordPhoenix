//! A separate Discord Web app window, like `TestCord`'s secondary partition.
//! Only a user action may start it. No data from the primary client is needed.
use std::{
   env,
   ffi::OsString,
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::{
      self,
      Write,
   },
   os::windows::fs::MetadataExt,
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
};

mod windows;

const APP: &str = "--app=https://discord.com/channels/@me";
const POLICY: &str =
   "A browser policy could reuse another profile. The second client stayed closed.";
const PROFILE_ERROR: &str = "Can't use the separate Discord profile. Check its folder permissions.";
const NO_BROWSER: &str = "Install Microsoft Edge, Chrome, Brave or Helium to open another client.";
const MISSING: &str = "Restore the browser you used for this profile, then try again.";
const BUSY: &str = "The second client is already open or starting. Check the taskbar.";
const START_FAILED: &str = "Couldn't start the second client. Check that its browser opens.";

struct Browser {
   id:         &'static str,
   executable: PathBuf,
}

fn browsers() -> Vec<Browser> {
   let mut found = Vec::new();
   for (id, suffix) in [
      ("edge", r"Microsoft\Edge\Application\msedge.exe"),
      ("chrome", r"Google\Chrome\Application\chrome.exe"),
      (
         "brave",
         r"BraveSoftware\Brave-Browser\Application\brave.exe",
      ),
      ("helium", r"imput\Helium\Application\chrome.exe"),
   ] {
      for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
         if let Some(root) = env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
         {
            let executable = root.join(suffix);
            if executable.is_file() {
               found.push(Browser { id, executable });
               break;
            }
         }
      }
   }
   found
}

// Never silently switch vendors on an established profile. A marker is an
// identifier from the fixed list above, never a path or command line.
fn select<'a>(choices: &'a [Browser], previous: Option<&str>) -> Result<&'a Browser, &'static str> {
   previous.map_or_else(
      || choices.first().ok_or(NO_BROWSER),
      |id| choices.iter().find(|b| b.id == id).ok_or(MISSING),
   )
}

fn plain(path: &Path, directory: bool) -> Result<bool, &'static str> {
   const REPARSE_POINT: u32 = 0x400;
   match fs::symlink_metadata(path) {
      Ok(m) if m.file_attributes() & REPARSE_POINT == 0 && m.is_dir() == directory => Ok(true),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
      _ => Err(PROFILE_ERROR),
   }
}

fn directory(path: &Path) -> Result<(), &'static str> {
   if !plain(path, true)? {
      fs::create_dir(path).map_err(|_| PROFILE_ERROR)?;
   }
   Ok(())
}

fn command(browser: &Browser, data: &Path) -> Command {
   let mut profile = OsString::from("--user-data-dir=");
   profile.push(data);
   let mut cmd = Command::new(&browser.executable);
   cmd.arg(profile)
      .args([
         "--no-first-run",
         "--no-default-browser-check",
         "--disable-background-mode",
         APP,
      ])
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
   cmd
}

struct Launch {
   command:  Command,
   pid_file: Option<PathBuf>,
   // The shortcut and the in-client button share this lock. No polling,
   // background service or dependence on a PID when the lock is free.
   _guard:   File,
}

fn prepare(local: &Path, choices: &[Browser]) -> Result<Launch, &'static str> {
   if !local.is_absolute() || !local.is_dir() {
      return Err(PROFILE_ERROR);
   }
   let parent = local.join("HaloCordProfiles");
   directory(&parent)?;
   let root = parent.join("Secondary");
   directory(&root)?;
   let lock = root.join("window.lock");
   plain(&lock, false)?;
   let guard = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(lock)
      .map_err(|_| PROFILE_ERROR)?;
   let state = root.join("window.pid");
   let pid_file = match guard.try_lock() {
      Ok(()) => {
         if plain(&state, false)? {
            fs::remove_file(&state).map_err(|_| PROFILE_ERROR)?;
         }
         Some(state)
      },
      Err(std::fs::TryLockError::WouldBlock) => {
         if !plain(&state, false)? || !can_reopen(&state) {
            return Err(BUSY);
         }
         None
      },
      Err(_) => return Err(PROFILE_ERROR),
   };

   let marker = root.join("browser");
   let data = root.join("Data");
   let has_data = plain(&data, true)?;
   let previous = if plain(&marker, false)? {
      if fs::metadata(&marker).map_err(|_| PROFILE_ERROR)?.len() > 16 {
         return Err(PROFILE_ERROR);
      }
      let value = fs::read_to_string(&marker).map_err(|_| PROFILE_ERROR)?;
      if !has_data && value.is_empty() {
         None
      } else {
         Some(value)
      }
   } else {
      if has_data {
         // Never adopt an unidentified existing profile.
         return Err(PROFILE_ERROR);
      }
      None
   };
   let browser = select(choices, previous.as_deref())?;
   if !windows::separate_profile_allowed(browser.id) {
      return Err(POLICY);
   }
   if previous.is_none() {
      let pending = root.join("browser.new");
      if plain(&pending, false)? {
         fs::remove_file(&pending).map_err(|_| PROFILE_ERROR)?;
      }
      File::create_new(&pending)
         .and_then(|mut file| file.write_all(browser.id.as_bytes()))
         .and_then(|()| fs::rename(&pending, &marker))
         .map_err(|_| PROFILE_ERROR)?;
   }
   directory(&data)?;
   plain(&data.join("Default"), true)?;
   Ok(Launch {
      command: command(browser, &data),
      pid_file,
      _guard: guard,
   })
}

fn can_reopen(path: &Path) -> bool {
   let Ok(meta) = fs::metadata(path) else {
      return false;
   };
   if meta.len() > 10
      || meta
         .modified()
         .ok()
         .and_then(|t| t.elapsed().ok())
         .is_none_or(|age| age.as_secs() < 10)
   {
      return false;
   }
   fs::read_to_string(path)
      .ok()
      .and_then(|s| s.parse().ok())
      .is_some_and(windows::only_other_windows)
}

/// Check or start the dedicated profile. Call on a worker, never on the
/// renderer: the lock stays held for the lifetime of the browser process.
pub fn open(prepare_only: bool) -> Result<(), &'static str> {
   let local = env::var_os("LOCALAPPDATA").ok_or(PROFILE_ERROR)?;
   let mut launch = prepare(Path::new(&local), &browsers())?;
   if !prepare_only {
      let mut browser = launch.command.spawn().map_err(|_| START_FAILED)?;
      if let Some(path) = launch.pid_file.as_ref() {
         // Losing this optional hint only disables reopening while another
         // window keeps the profile alive. It never selects the profile.
         let _ = File::create_new(path).and_then(|mut f| write!(f, "{}", browser.id()));
      }
      let status = browser.wait().map_err(|_| START_FAILED)?;
      if !status.success() {
         return Err(START_FAILED);
      }
   }
   Ok(())
}

#[cfg(test)]
mod tests {
   use super::*;

   fn browser(id: &'static str) -> Browser {
      Browser {
         id,
         executable: PathBuf::from(r"C:\Program Files\Example\browser.exe"),
      }
   }

   #[test]
   fn remembered_browser_cannot_be_swapped_or_injected() {
      let choices = [browser("edge"), browser("chrome")];
      assert_eq!(select(&choices, None).unwrap().id, "edge");
      assert_eq!(select(&choices, Some("chrome")).unwrap().id, "chrome");
      assert_eq!(select(&[], None).err(), Some(NO_BROWSER));
      for bad in ["brave", "", "edge --extra", r"C:\other.exe"] {
         assert_eq!(select(&choices, Some(bad)).err(), Some(MISSING));
      }
   }

   #[test]
   fn separate_arguments_for_paths_with_spaces_and_unicode() {
      let dir = Path::new(r"C:\Users\José & Pat\AppData\Local\HaloCordProfiles\Secondary\Data");
      let cmd = command(&browser("edge"), dir);
      let args: Vec<_> = cmd.get_args().collect();
      assert_eq!(args.len(), 5);
      assert_eq!(
         args[0],
         OsString::from(format!("--user-data-dir={}", dir.display()))
      );
      assert_eq!(args[4], "--app=https://discord.com/channels/@me");
   }

   #[test]
   fn refuses_relative_roots() {
      assert_eq!(
         prepare(Path::new("."), &[browser("edge")]).err(),
         Some(PROFILE_ERROR)
      );
   }

   #[test]
   fn interrupted_setup_recovers_only_before_browser_data_exists() {
      let base = env::temp_dir().join(format!("hc-incomplete-{}", std::process::id()));
      let root = base.join("HaloCordProfiles").join("Secondary");
      fs::create_dir_all(&root).unwrap();
      fs::write(root.join("browser"), "").unwrap();
      fs::write(root.join("browser.new"), "hel").unwrap();
      let choices = [browser("helium")];
      drop(prepare(&base, &choices).unwrap());
      assert_eq!(fs::read(root.join("browser")).unwrap(), b"helium");
      assert!(!root.join("browser.new").exists());
      fs::write(root.join("browser"), "").unwrap();
      assert_eq!(prepare(&base, &choices).err(), Some(MISSING));
      fs::remove_dir_all(base).unwrap();
   }

   #[test]
   fn only_one_window_and_same_data_after_close() {
      let base = env::temp_dir().join(format!("hc-secondary-{}", std::process::id()));
      fs::create_dir(&base).unwrap();
      let choices = [browser("helium")];
      let root = base.join("HaloCordProfiles").join("Secondary");
      let first = prepare(&base, &choices).unwrap();
      let sentinel = root.join("Data").join("test-marker");
      fs::write(&sentinel, b"untouched").unwrap();
      assert_eq!(prepare(&base, &choices).err(), Some(BUSY));
      drop(first);
      let second = prepare(&base, &[browser("edge"), browser("helium")]).unwrap();
      assert_eq!(fs::read(root.join("browser")).unwrap(), b"helium");
      assert_eq!(fs::read(&sentinel).unwrap(), b"untouched");
      drop(second);
      assert_eq!(prepare(&base, &[]).err(), Some(MISSING));
      fs::remove_file(root.join("browser")).unwrap();
      assert_eq!(prepare(&base, &choices).err(), Some(PROFILE_ERROR));
      fs::remove_dir_all(base).unwrap();
   }
}
