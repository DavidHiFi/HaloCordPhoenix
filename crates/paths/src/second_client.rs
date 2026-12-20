//! Windows Multi Instance. Share program files and seed appearance, never
//! Discord state. Every profile has independent data and launch locks.
use std::{
   env,
   fs::{
      self,
      File,
      OpenOptions,
   },
   io,
   os::windows::fs::MetadataExt,
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
   time::{
      Duration,
      Instant,
   },
};

use crate::{
   HOME,
   LAUNCHER,
};

mod appearance;
mod preferences;
mod profiles;
mod windows;

pub use profiles::{
   Client,
   ClientState,
   list,
   rename,
};

const PROFILE: &str = "Can't use this profile. Check its location and permissions.";
const INSTALL: &str =
   "Install HaloCord and its native Phoenix build before opening another window.";
const COPY: &str =
   "Couldn't prepare this client. Check disk space and close that window before trying again.";
const BUSY: &str = "This HaloCord client is already open or starting. Check the taskbar.";
const START: &str = "This client didn't finish starting. Check the HaloCord installation.";
const SECOND: &str = "HALOCORD_SECONDARY";
/// Applied on both first launch and native relaunch.
pub const FLAGS: [&str; 3] = ["--multi-instance", "--start-inactive", "--no-tray"];
const MARK: &str = "native-profile-v1";
const EXE: &str = "DiscordDevelopment.exe";
type Result<T> = std::result::Result<T, &'static str>;

#[must_use]
pub fn is_secondary() -> bool {
   env::var_os(SECOND).is_some()
}

fn plain(path: &Path, directory: bool) -> Result<bool> {
   match fs::symlink_metadata(path) {
      Ok(m) if m.file_attributes() & 0x400 == 0 && m.is_dir() == directory => Ok(true),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
      _ => Err(PROFILE),
   }
}

fn directory(path: &Path) -> Result<()> {
   if !plain(path, true)?
      && let Err(e) = fs::create_dir(path)
      && (e.kind() != io::ErrorKind::AlreadyExists || !plain(path, true)?)
   {
      return Err(PROFILE);
   }
   Ok(())
}

// A new file in the destination directory is renamed only after the copy
// succeeds. Never write through a link or truncate a previously working file.
fn mirror_file(from: &Path, to: &Path) -> Result<()> {
   if !plain(from, false)? {
      return Err(INSTALL);
   }
   let source = fs::metadata(from).map_err(|_| COPY)?;
   if source.len() == 0 {
      return Err(INSTALL);
   }
   if plain(to, false)? {
      let current = fs::metadata(to).map_err(|_| COPY)?;
      if source.len() == current.len() && source.last_write_time() == current.last_write_time() {
         return Ok(());
      }
   }
   let temp = to.with_added_extension("native-next");
   if plain(&temp, false)? {
      fs::remove_file(&temp).map_err(|_| COPY)?;
   }
   let mut src = File::open(from).map_err(|_| COPY)?;
   let mut dst = File::create_new(&temp).map_err(|_| COPY)?;
   if io::copy(&mut src, &mut dst).map_err(|_| COPY)? != source.len() {
      return Err(COPY);
   }
   dst.set_modified(source.modified().map_err(|_| COPY)?)
      .map_err(|_| COPY)?;
   drop(dst);
   fs::rename(temp, to).map_err(|_| COPY)
}

fn program_files(from: &Path, to: &Path, level: usize) -> Result<()> {
   if !plain(from, true)? || level > 6 {
      return Err(INSTALL);
   }
   directory(to)?;
   for item in fs::read_dir(from).map_err(|_| INSTALL)? {
      let item = item.map_err(|_| COPY)?;
      let name = item.file_name();
      let path = item.path();
      if item.file_type().map_err(|_| COPY)?.is_dir() {
         if level > 0 || name == "modules" {
            program_files(&path, &to.join(name), level + 1)?;
         }
      } else if matches!(
         path.extension().and_then(|s| s.to_str()),
         Some("exe" | "dll" | "kef" | "ico")
      ) || name == "discord-packaging.json"
         || name == "ThirdPartyNotices.html"
      {
         mirror_file(&path, &to.join(name))?;
      }
   }
   Ok(())
}

struct Prepared {
   command:          Command,
   image:            PathBuf,
   expected_runtime: PathBuf,
   data:             PathBuf,
   _guard:           File,
}

#[cfg(test)]
fn prepare(local: &Path) -> Result<Prepared> {
   prepare_or_reopen(local, Some(2), false)?.ok_or(BUSY)
}

fn runtime_source(local: &Path) -> Result<PathBuf> {
   // Older launchers can take over Windows startup. On those PCs the
   // companion must have its own matching, multi-instance aware runtime.
   let install =
      if plain(&local.join(HOME), true)? && plain(&local.join(HOME).join(LAUNCHER), false)? {
         local.join(HOME)
      } else {
         let base = local.join("HaloCord");
         let companion = base.join("SecondClient");
         if !plain(&base, true)? || !plain(&companion, true)? {
            return Err(INSTALL);
         }
         companion.join("Runtime")
      };
   if !plain(&install, true)?
      || !plain(&install.join(LAUNCHER), false)?
      || !plain(&install.join("phoenix.dll"), false)?
   {
      return Err(INSTALL);
   }

   Ok(install)
}

fn prepare_or_reopen(local: &Path, number: Option<u32>, reopen: bool) -> Result<Option<Prepared>> {
   if !local.is_absolute() || !plain(local, true)? {
      return Err(PROFILE);
   }
   let original = local.join("DiscordPhoenix");
   let source = original.join("app");
   if !plain(&original, true)?
      || !plain(&source, true)?
      || !plain(&source.join(EXE), false)?
      || !plain(&source.join("discord_media.exe"), false)?
   {
      return Err(INSTALL);
   }
   let install = runtime_source(local)?;

   let (root, guard) = profiles::claim(local, number)?;
   let private = root.join("Local");
   let roaming = root.join("Roaming");
   let temp = root.join("Temp");
   let data = private.join("DiscordPhoenix");
   let runtime = private.join(HOME);
   let settings = data.join("halocord");
   // Avoid matching primary-only watchdogs that look for DiscordPhoenix\\app.
   let app = data.join("client");
   let image = app.join(EXE);
   for dir in [&private, &roaming, &temp, &data, &runtime, &settings, &app] {
      directory(dir)?;
   }
   if windows::in_use(&runtime.join(LAUNCHER))? {
      return Err(BUSY);
   }
   if windows::in_use(&image)? {
      if reopen && windows::reopen_tray(&image)? {
         return Ok(None);
      }
      return Err(BUSY);
   }
   check_data(&data)?;
   program_files(&source, &app, 0)?;
   // Never let a fresh seed take precedence over a pre-migration profile.
   // The launcher owns migration and finishes it before the following start.
   if crate::data_dir(&data) == settings {
      appearance::seed(&original, &settings)?;
   }
   for name in [LAUNCHER, "phoenix.dll", "version.txt"] {
      if name != "version.txt" || plain(&install.join(name), false)? {
         mirror_file(&install.join(name), &runtime.join(name))?;
      }
   }
   let mut command = Command::new(runtime.join(LAUNCHER));
   for (key, _) in env::vars_os() {
      if key.to_str().is_some_and(|k| {
         let k = k.to_ascii_uppercase();
         [
            "SUNBIRD_",
            "HALOCORD_",
            "PHOENIX_",
            "LIBDISCORD_",
            "DISCORD_",
         ]
         .iter()
         .any(|prefix| k.starts_with(prefix))
      }) {
         command.env_remove(key);
      }
   }
   command
      .current_dir(&runtime)
      .env(SECOND, "1")
      .env("LOCALAPPDATA", &private)
      .env("APPDATA", &roaming)
      .env("TEMP", &temp)
      .env("TMP", &temp)
      .env("LIBDISCORD_DATA_DIR", &data)
      .env("DISCORD_USER_DATA_DIR", &data)
      .env("PHOENIX_HOME", &settings)
      .env("DISCORD_DESKTOP_MULTI_INSTANCE", "1")
      .arg("--discord")
      .arg(&app)
      .arg(runtime.join("phoenix.dll"))
      .arg("--")
      .args(FLAGS)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
   Ok(Some(Prepared {
      command,
      image,
      expected_runtime: runtime.join("phoenix.dll"),
      data,
      _guard: guard,
   }))
}

fn check_data(data: &Path) -> Result<()> {
   for name in [
      "accounts",
      "store",
      "cache",
      "modules",
      "webview",
      "voice-data",
      "logs",
      "sunbird",
      "halocord/plugins",
      "halocord/storage",
      "halocord/themes",
      "halocord/native",
   ] {
      plain(&data.join(name), true)?;
   }
   for name in [
      "accounts.json",
      "session.json",
      "app.lock",
      "app.port",
      "device_prefs.json",
   ] {
      plain(&data.join(name), false)?;
   }
   Ok(())
}

/// Refresh appearance only on explicit request from the main client.
/// A private profile must already exist, be closed and have finished migration.
pub fn copy_panel(number: u32) -> Result<()> {
   let (base, current) = profiles::context()?;
   if current != 1 {
      return Err("Copy a layout from the main HaloCord window.");
   }
   copy_panel_from(&base, number)
}

fn copy_panel_from(base: &Path, number: u32) -> Result<()> {
   let (root, _guard) = profiles::existing(base, number)?;
   let local = root.join("Local");
   let data = local.join("DiscordPhoenix");
   let source = base.join("DiscordPhoenix");
   for dir in [
      &local,
      &source,
      &data,
      &local.join(HOME),
      &data.join("client"),
      &data.join(crate::DATA),
   ] {
      if !plain(dir, true)? {
         return Err(PROFILE);
      }
   }
   if windows::in_use(&local.join(HOME).join(LAUNCHER))?
      || windows::in_use(&data.join("client").join(EXE))?
   {
      return Err(BUSY);
   }
   check_data(&data)?;
   if crate::data_dir(&data) != data.join(crate::DATA) {
      return Err("Open this profile once to finish its upgrade, then close it and try again.");
   }
   appearance::copy_panel(&source, &data.join(crate::DATA))
}

/// Keep the creation lock until the native client owns a window. The launcher
/// itself normally returns before Phoenix has finished initialising.
pub fn open(prepare_only: bool) -> Result<()> {
   open_profile(Some(2), prepare_only)
}

/// Reuse a named native profile or allocate a new one with `None`.
/// The existing Start menu shortcut still selects profile two.
pub fn open_profile(number: Option<u32>, prepare_only: bool) -> Result<()> {
   let (base, current) = profiles::context()?;
   if number == Some(current) {
      return Err(BUSY);
   }
   let Some(mut target) = prepare_or_reopen(&base, number, !prepare_only)? else {
      return Ok(());
   };
   if prepare_only {
      return Ok(());
   }
   let mut child = target.command.spawn().map_err(|_| START)?;
   let start = Instant::now();
   let mut exited = false;
   while start.elapsed() < Duration::from_secs(100) {
      if !exited && let Some(status) = child.try_wait().map_err(|_| START)? {
         if !status.success() {
            return Err(START);
         }
         exited = true;
      }
      if exited
         && target.data.join("device_prefs.json").is_file()
         && target.data.join("halocord").join("plugins").is_dir()
         && windows::ready(&target.image, &target.expected_runtime)?
      {
         return Ok(());
      }
      std::thread::sleep(Duration::from_millis(500));
   }
   Err(START)
}

#[cfg(test)]
mod tests {
   use std::sync::atomic::{
      AtomicUsize,
      Ordering,
   };

   use super::*;

   pub(super) struct Fixture(pub(super) PathBuf);
   impl Fixture {
      pub(super) fn new() -> Self {
         static COUNT: AtomicUsize = AtomicUsize::new(0);
         let n = COUNT.fetch_add(1, Ordering::Relaxed);
         let dir = env::temp_dir().join(format!("hc pair {} {n}", std::process::id()));
         fs::create_dir(&dir).unwrap();
         let app = dir.join("DiscordPhoenix/app");
         fs::create_dir_all(&app).unwrap();
         for name in [EXE, "discord_media.exe", "discord-packaging.json"] {
            fs::write(app.join(name), b"program").unwrap();
         }
         fs::create_dir(dir.join(HOME)).unwrap();
         for name in [LAUNCHER, "phoenix.dll"] {
            fs::write(dir.join(HOME).join(name), b"halocord").unwrap();
         }
         Self(dir)
      }
   }
   impl Drop for Fixture {
      fn drop(&mut self) {
         fs::remove_dir_all(&self.0).unwrap();
      }
   }

   #[test]
   fn never_copies_login_or_settings() {
      let f = Fixture::new();
      for name in [
         "accounts.json",
         "app/session.json",
         "app/plugin.conf",
         "device_prefs.json",
      ] {
         fs::write(f.0.join("DiscordPhoenix").join(name), b"private fixture").unwrap();
      }
      fs::write(f.0.join(HOME).join("discord.txt"), b"private").unwrap();
      let prep = prepare(&f.0).unwrap();
      assert!(prep.image.is_file());
      for name in [
         "accounts.json",
         "app/session.json",
         "app/plugin.conf",
         "device_prefs.json",
         "../HaloCordPhoenix/discord.txt",
      ] {
         assert!(!prep.data.join(name).exists());
      }
      let args = prep.command.get_args().collect::<Vec<_>>();
      assert_eq!(args[0], "--discord");
      assert_eq!(Path::new(args[1]), prep.data.join("client"));
      assert_eq!(args[4], "--multi-instance");
      assert_eq!(args[5], "--start-inactive");
      for key in ["LIBDISCORD_DATA_DIR", "DISCORD_USER_DATA_DIR"] {
         let dir = prep
            .command
            .get_envs()
            .find(|(k, _)| *k == key)
            .unwrap()
            .1
            .unwrap();
         assert_eq!(Path::new(dir), prep.data);
      }
   }

   #[test]
   fn refuses_overlap_and_keeps_the_second_profile_on_upgrade() {
      let f = Fixture::new();
      let first = prepare(&f.0).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(BUSY));
      fs::write(first.data.join("session.json"), b"second fixture").unwrap();
      drop(first);
      fs::write(f.0.join("DiscordPhoenix/app").join(EXE), b"updated program").unwrap();
      let second = prepare(&f.0).unwrap();
      assert_eq!(fs::read(second.image).unwrap(), b"updated program");
      assert_eq!(
         fs::read(second.data.join("session.json")).unwrap(),
         b"second fixture"
      );
   }

   #[test]
   fn cannot_adopt_unknown_profile_or_nested_launch() {
      let f = Fixture::new();
      fs::create_dir_all(f.0.join("HaloCordProfiles/Native/Local")).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(PROFILE));
      assert_eq!(prepare(Path::new(".")).err(), Some(PROFILE));
   }

   #[test]
   fn missing_loader_stays_closed() {
      let f = Fixture::new();
      fs::remove_file(f.0.join(HOME).join("phoenix.dll")).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(INSTALL));
      assert!(!f.0.join("HaloCordProfiles").exists());
   }

   #[test]
   fn older_install_needs_a_dedicated_runtime() {
      let f = Fixture::new();
      let runtime = f.0.join("HaloCord/SecondClient/Runtime");
      fs::create_dir_all(runtime.parent().unwrap()).unwrap();
      fs::rename(f.0.join(HOME), &runtime).unwrap();
      let launch = prepare(&f.0).unwrap();
      let copied = launch.data.parent().unwrap().join(HOME);
      assert_eq!(
         Path::new(launch.command.get_program()),
         copied.join(LAUNCHER)
      );
      assert!(copied.join("phoenix.dll").is_file());
      drop(launch);
      fs::rename(runtime, f.0.join(crate::LEGACY_HOME)).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(INSTALL));
   }

   #[test]
   fn windowless_process_is_busy_only_at_its_own_path() {
      let exe = env::current_exe().unwrap();
      assert!(windows::in_use(&exe).unwrap());
      assert!(!windows::in_use(&exe.join("different").join(exe.file_name().unwrap())).unwrap());
   }
}
