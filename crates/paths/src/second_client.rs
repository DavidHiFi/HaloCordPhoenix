//! Windows Multi Instance. Share program files and seed appearance, never
//! Discord state. Every profile has independent data and launch locks.
use std::{
   env,
   ffi::OsStr,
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
mod installation;
mod legacy_catalogue;
mod origin;
mod preferences;
mod profiles;
mod receipts;
mod sources;
mod testcord;
mod windows;
pub use appearance::local_plugins::LocalPlan;
pub use profiles::{
   Client,
   ClientState,
   ProfileGuard,
   ProfileIdentity,
   ProfileKey,
   list,
   rename,
};

const PROFILE: &str = "Can't use this profile. Check its location and permissions.";
const INSTALL: &str =
   "Install HaloCord and its native Phoenix build before opening another window.";
const COPY: &str =
   "Couldn't prepare this client. Check disk space and close that window before trying again.";
const BUSY: &str = "This HaloCord client is already open or starting. Check the taskbar.";
const SETUP_BUSY: &str = "HaloCord Setup is busy. Wait for it to finish and try again.";
const START: &str = "This client didn't finish starting. Check the HaloCord installation.";
const SECOND: &str = "HALOCORD_SECONDARY";
/// Applied on both first launch and native relaunch.
pub const FLAGS: [&str; 3] = ["--multi-instance", "--start-inactive", "--no-tray"];
const MARK: &str = "native-profile-v1";
const PACKAGING: &str = "discord-packaging.json";
const CLIENT_NAMES: [&str; 4] = [
   "Discord.exe",
   "DiscordDevelopment.exe",
   "DiscordCanary.exe",
   "DiscordPTB.exe",
];
type Result<T> = std::result::Result<T, &'static str>;

const SAVING: &str = "profile-saving.lock";
const PENDING: &str = "The main client has unsaved changes. Wait for it to save, then try again.";

/// Open once at startup. The settings queue holds a shared lock only while
/// the on-disk choices are stale. Process exit releases it, even on a crash.
pub fn save_signal(home: &Path) -> Result<File> {
   directory(home)?;
   let path = home.join(SAVING);
   plain(&path, false)?;
   OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(path)
      .map_err(|_| PROFILE)
}

// Opening Client 3 from Client 2 cannot flush Client 1's in-memory queue.
// Only hold the lock across reads of the small settings files. Never keep
// the writer waiting during package verification or writes to another profile.
fn with_saved<T>(home: &Path, read: impl FnOnce() -> Result<T>) -> Result<T> {
   if !plain(home, true)? {
      return read();
   }
   let file = save_signal(home)?;
   file.try_lock().map_err(|_| PENDING)?;
   read()
}

fn require_saved(home: &Path) -> Result<()> {
   let path = home.join(SAVING);
   if !plain(&path, false)? {
      return Ok(());
   }
   let file = OpenOptions::new()
      .read(true)
      .write(true)
      .open(path)
      .map_err(|_| PROFILE)?;
   file.try_lock().map_err(|_| PENDING)
}

#[must_use]
pub fn is_secondary() -> bool {
   env::var_os(SECOND).is_some()
}

/// Only a registered local profile can receive controls. Never substitute
/// the main client on a malformed or incomplete peer launch.
#[must_use]
pub fn current_number() -> Option<u32> {
   static PROFILE_NUMBER: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
   *PROFILE_NUMBER.get_or_init(|| profiles::context().ok().map(|(_, number)| number))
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

fn allowed_client_name(name: &OsStr) -> Option<&'static str> {
   CLIENT_NAMES
      .into_iter()
      .find(|allowed| name.eq_ignore_ascii_case(allowed))
}

fn is_client_name(name: &OsStr) -> bool {
   allowed_client_name(name).is_some()
}

fn source_client_name(app: &Path) -> Result<&'static str> {
   let packaging = app.join(PACKAGING);
   if plain(&packaging, false)? {
      let manifest = fs::read_to_string(packaging).map_err(|_| INSTALL)?;
      // Use the same literal field the launcher reads. Only known bare names
      // can become paths, even when the package names another executable.
      if let Some((_, rest)) = manifest.split_once("\"runtime_executable\"") {
         let name = rest
            .trim_start()
            .strip_prefix(':')
            .ok_or(INSTALL)?
            .trim_start()
            .strip_prefix('"')
            .ok_or(INSTALL)?;
         let name = allowed_client_name(OsStr::new(name.split_once('"').ok_or(INSTALL)?.0))
            .ok_or(INSTALL)?;
         return if plain(&app.join(name), false)? {
            Ok(name)
         } else {
            Err(INSTALL)
         };
      }
   }
   // Older packages such as build 2498 do not name the executable.
   let mut found = None;
   for name in CLIENT_NAMES {
      if plain(&app.join(name), false)? && found.replace(name).is_some() {
         return Err(INSTALL);
      }
   }
   found.ok_or(INSTALL)
}

struct Prepared {
   number:           u32,
   command:          Command,
   image:            PathBuf,
   expected_runtime: PathBuf,
   data:             PathBuf,
   write_guard:      File,
   _guard:           File,
   _profile:         ProfileGuard,
}

#[cfg(test)]
fn prepare(local: &Path) -> Result<Prepared> {
   prepare_or_reopen(local, 1, Some(2), false, &mut None)?.ok_or(BUSY)
}

fn stable_install(local: &Path) -> Result<File> {
   use std::os::windows::fs::OpenOptionsExt as _;

   // Hold the same path as Setup's exclusive, delete-on-close handle.
   // Create without truncating and deny deletion until every reader exits.
   let path = local.join(crate::SETUP_LOCK);
   plain(&path, false)?;
   let file = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
      .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
      .open(path)
      .map_err(|e| {
         if e.raw_os_error() == Some(32) {
            SETUP_BUSY
         } else {
            PROFILE
         }
      })?;
   if !crate::has_one_link(&file).map_err(|_| PROFILE)?
      || file.metadata().map_err(|_| PROFILE)?.file_attributes() & 0x400 != 0
   {
      return Err(PROFILE);
   }
   Ok(file)
}

fn runtime_source(local: &Path) -> Result<PathBuf> {
   let companion_runtime = local.join("HaloCord").join("SecondClient").join("Runtime");
   let candidates = [
      local.join(HOME),
      companion_runtime.clone(),
      local.join(crate::LEGACY_HOME),
   ];
   for install in candidates {
      if install == companion_runtime {
         let base = local.join("HaloCord");
         let companion = base.join("SecondClient");
         if !plain(&base, true)? || !plain(&companion, true)? {
            continue;
         }
      }
      if plain(&install, true)?
         && plain(&install.join(LAUNCHER), false)?
         && plain(&install.join("phoenix.dll"), false)?
      {
         return Ok(install);
      }
   }
   Err(INSTALL)
}

fn main_origin(local: &Path, current: u32) -> Result<origin::Origin> {
   #[cfg(test)]
   if current == 1 {
      return origin::resolve_for_test(local);
   }
   origin::resolve(local, current)
}

fn observed_main(
   local: &Path,
   current: u32,
   snapshot: &windows::Snapshot,
) -> Result<origin::Origin> {
   let main = main_origin(local, current)?;
   Ok(active_build(local, main, snapshot))
}

fn active_build(
   local: &Path,
   main: origin::Origin,
   snapshot: &windows::Snapshot,
) -> origin::Origin {
   origin::observed(local, main, |path| {
      let (image, state) = snapshot.client(path)?;
      if state == ClientState::Starting {
         return None;
      }
      allowed_client_name(image.file_name()?)
   })
}

fn prepare_or_reopen(
   local: &Path,
   current: u32,
   number: Option<u32>,
   reopen: bool,
   reserved: &mut Option<ProfileKey>,
) -> Result<Option<Prepared>> {
   if !local.is_absolute() || !plain(local, true)? {
      return Err(PROFILE);
   }
   let _install = stable_install(local)?;
   // Reject a bad origin before creating the profile container. Resolve
   // it again under the launcher lock in case the installation changed.
   main_origin(local, current)?;
   let install = runtime_source(local)?;
   let _release = profiles::main_read_lock(local)?;
   let main = main_origin(local, current)?;

   let (root, guard) = profiles::claim(local, number)?;
   let number = root
      .file_name()
      .and_then(std::ffi::OsStr::to_str)
      .and_then(profiles::parse)
      .ok_or(PROFILE)?;
   let (key, profile) = ProfileKey::reserved(&root, number)?;
   *reserved = Some(key);
   let write_guard = profiles::write_lock(&root, Duration::ZERO)?;
   let private = root.join("Local");
   let roaming = root.join("Roaming");
   let temp = root.join("Temp");
   let data = private.join("DiscordPhoenix");
   let runtime = private.join(HOME);
   let settings = data.join(crate::DATA);
   // Avoid matching primary-only watchdogs that look for DiscordPhoenix\\app.
   let app = data.join("client");
   for dir in [&private, &roaming, &temp, &data, &runtime, &settings, &app] {
      plain(dir, true)?;
   }
   // Inventory the main and target once, under the profile lock.
   let snapshot = windows::Snapshot::capture()?;
   if snapshot.launcher(&runtime.join(LAUNCHER)) {
      return Err(BUSY);
   }
   if let Some((image, state)) = snapshot.client(&app) {
      if reopen
         && matches!(state, ClientState::Hidden | ClientState::Minimized)
         && windows::show_inactive(image)?
      {
         return Ok(None);
      }
      return Err(BUSY);
   }
   snapshot.require_readable_images()?;
   let main = active_build(local, main, &snapshot);
   let client = main.client;
   check_data(&data)?;
   installation::recover(&root)?;
   appearance::recover(&settings)?;
   for dir in [&private, &roaming, &temp, &data, &runtime, &settings, &app] {
      directory(dir)?;
   }
   // Resolve the profile before setting PHOENIX_HOME, even for an older
   // installed launcher. A partial migration must never look like a new login.
   migrate_private(&data)?;
   appearance::seed(&main.data, &settings)?;
   installation::refresh(&root, &main.app, &install, client)?;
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
      .env(origin::MAIN_APP, &main.app)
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
      number,
      command,
      image: app.join(client),
      expected_runtime: runtime.join("phoenix.dll"),
      data,
      write_guard,
      _guard: guard,
      _profile: profile,
   }))
}

fn migrate_private(data: &Path) -> Result<()> {
   crate::move_data(data).map_err(|_| PROFILE)?;
   if crate::data_dir(data) != data.join(crate::DATA) {
      return Err(PROFILE);
   }
   check_data(data)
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
      "halocord",
      "halocord/plugins",
      "halocord/storage",
      "halocord/themes",
      "halocord/native",
   ] {
      plain(&data.join(name), true)?;
   }
   for name in ["app.lock", "app.port"] {
      plain(&data.join(name), false)?;
   }
   // Regular hard links are not reparse points. Keep access grants and
   // login files local even if another profile's file was linked here.
   for name in [
      "accounts.json",
      "session.json",
      "device_prefs.json",
      "halocord/native.json",
      "halocord/plugins.json",
      "halocord/themes.json",
      "halocord/account-buttons.conf",
      "halocord/plugin-sources.json",
      "halocord/repos.json",
   ] {
      crate::file_guard(&data.join(name)).map_err(|_| PROFILE)?;
   }
   Ok(())
}

/// Separate from the launcher's file lock, which the child itself needs.
pub fn begin_setup_open(local: &Path) -> Result<File> {
   profiles::setup_open_lock(local)
}

/// Check the entire selected channel, including an older active build.
/// Only the explicit Show action may reveal a tray or minimised window.
pub fn main_window_state(local: &Path, show: bool) -> Result<ClientState> {
   let snapshot = windows::Snapshot::capture()?;
   let main = observed_main(local, 1, &snapshot)?;
   let home = local.join(HOME);
   if let Some((image, state)) = snapshot.client(&main.app) {
      if state == ClientState::Starting {
         return Ok(state);
      }
      if !windows::ready(image, &home.join("phoenix.dll"))? {
         return Ok(ClientState::Unavailable);
      }
      if show && matches!(state, ClientState::Hidden | ClientState::Minimized) {
         windows::show_inactive(image)?;
         return Ok(ClientState::Starting);
      }
      return Ok(state);
   }
   if snapshot.uses_main(&main) || snapshot.launcher(&home.join(LAUNCHER)) {
      return Ok(ClientState::Starting);
   }
   snapshot.require_readable_images()?;
   Ok(ClientState::Closed)
}

/// Show an existing inactive window. A stale row must never install or
/// launch a profile that has since closed.
pub fn show_profile(number: u32) -> Result<()> {
   find_profile(number, WindowAction::Show)
}

/// Explicit manager action only. A hidden or replaced client is not opened.
pub fn switch_profile(number: u32) -> Result<()> {
   find_profile(number, WindowAction::Switch)
}

#[derive(Clone, Copy)]
enum WindowAction { Show, Switch }

fn find_profile(number: u32, action: WindowAction) -> Result<()> {
   let (base, current) = profiles::context()?;
   if number == current || number == 0 {
      return Err(PROFILE);
   }
   if number == 1 {
      let _install = stable_install(&base)?;
      let snapshot = windows::Snapshot::capture()?;
      let main = observed_main(&base, current, &snapshot)?;
      return reveal(
         &snapshot,
         &main.app,
         action,
         "The main window closed. Start it from your HaloCord shortcut.",
      );
   }
   show_existing(&base, number, action)
}

fn show_existing(base: &Path, number: u32, action: WindowAction) -> Result<()> {
   let (root, _guard) = profiles::existing(base, number)?;
   let local = root.join("Local");
   let data = local.join("DiscordPhoenix");
   let app = data.join("client");
   for dir in [&local, &data, &app] {
      if !plain(dir, true)? {
         return Err(PROFILE);
      }
   }
   reveal(
      &windows::Snapshot::capture()?,
      &app,
      action,
      "That window has closed. Choose Open to start it again.",
   )
}

fn reveal(snapshot: &windows::Snapshot, app: &Path, action: WindowAction, closed: &'static str) -> Result<()> {
   match snapshot.client(app) {
      Some((image, ClientState::Hidden | ClientState::Minimized))
         if matches!(action, WindowAction::Show) && windows::show_inactive(image)? =>
      {
         Ok(())
      },
      Some((image, ClientState::Open)) => match action {
         WindowAction::Switch => windows::switch_visible(image),
         WindowAction::Show => Ok(()),
      },
      Some(_) => Err(BUSY),
      None => Err(closed),
   }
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

/// Sync missing plugins, themes, native modules, icons, and settings from
/// the main client to a closed peer profile. Returns `(plugins, themes)`.
pub fn copy_missing(number: u32) -> Result<(usize, usize)> {
   with_main_and_peer(number, appearance::copy_missing_packages)
}

/// Alias for [`copy_missing`] used by `--sync-main`.
pub fn sync_from_main(number: u32) -> Result<(usize, usize)> {
   with_main_and_peer(number, appearance::copy_missing_packages)
}

/// Review local package names and their on/off state before authorising a copy.
pub fn review_local(
   number: u32,
   inspect_default: fn(&str, &[u8]) -> Option<bool>,
) -> Result<LocalPlan> {
   with_main_and_peer(number, |main, peer| {
      appearance::local_plugins::review(main, peer, number, inspect_default)
   })
}

/// Recheck the exact plan under the destination's exclusive profile lock.
pub fn copy_local(
   plan: &LocalPlan,
   inspect_default: fn(&str, &[u8]) -> Option<bool>,
) -> Result<usize> {
   with_main_and_peer(plan.number(), |main, peer| {
      appearance::local_plugins::apply(main, peer, plan, inspect_default)
   })
}

fn with_main_and_peer<T>(number: u32, action: impl FnOnce(&Path, &Path) -> Result<T>) -> Result<T> {
   let (base, current) = profiles::context()?;
   if current != 1 || number < 2 {
      return Err("Copy plugins and themes from the main HaloCord window.");
   }
   let main = main_origin(&base, 1)?;
   if !plain(&main.data, true)? {
      return Err(PROFILE);
   }
   with_closed_peer(&base, number, |settings| action(&main.data, settings))
}

/// Serialise the launcher, including a native restart, with profile
/// edits. Keep the returned file alive until the launcher has started the
/// native client.
pub fn lock_for_launch() -> Result<File> {
   if !is_secondary() {
      let (base, _) = profiles::context()?;
      return profiles::main_write_lock(&base, Duration::from_secs(10));
   }
   let root = profiles::launch_root()?;
   let guard = profiles::write_lock(&root, Duration::from_secs(10))?;
   installation::require_complete(&root)?;
   let local = root.join("Local");
   let data = local.join("DiscordPhoenix");
   let settings = data.join(crate::DATA);
   for dir in [&local, &data, &settings] {
      if !plain(dir, true)? {
         return Err(PROFILE);
      }
   }
   check_data(&data)?;
   appearance::recover(&settings)?;
   migrate_private(&data)?;
   Ok(guard)
}

fn copy_panel_from(base: &Path, number: u32) -> Result<()> {
   let main = main_origin(base, 1)?;
   if !plain(&main.data, true)? {
      return Err(PROFILE);
   }
   with_closed_peer(base, number, |settings| {
      appearance::copy_panel(&main.data, settings)
   })
}

fn with_closed_peer<T>(
   base: &Path,
   number: u32,
   action: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
   let (root, _guard) = profiles::existing(base, number)?;
   let _write_guard = profiles::write_lock(&root, Duration::ZERO)?;
   let local = root.join("Local");
   let data = local.join("DiscordPhoenix");
   let runtime = local.join(HOME);
   let app = data.join("client");
   let settings = data.join(crate::DATA);
   for dir in [&local, &data, &runtime, &app, &settings] {
      if !plain(dir, true)? {
         return Err(PROFILE);
      }
   }
   let snapshot = windows::Snapshot::capture()?;
   if snapshot.launcher(&runtime.join(LAUNCHER)) || snapshot.client(&app).is_some() {
      return Err(BUSY);
   }
   snapshot.require_readable_images()?;
   check_data(&data)?;
   if crate::data_dir(&data) != settings {
      return Err("Open this profile once to finish its upgrade, then close it and try again.");
   }
   appearance::recover(&settings)?;
   action(&settings)
}

/// Validate a `TestCord` JSON export without displaying its contents.
///
/// Writing requires an explicit profile number and a closed destination.
/// Counts supported preferences, including any already set.
pub fn import_panel(path: &Path, number: u32, apply: bool) -> Result<usize> {
   let (local, current) = profiles::context()?;
   if current != 1 || number == 0 {
      return Err(PROFILE);
   }
   import_from(&local, path, number, apply)
}

fn import_from(base: &Path, path: &Path, number: u32, apply: bool) -> Result<usize> {
   const BAD_EXPORT: &str =
      "Use a TestCord settings JSON file with supported layout or shortcut settings.";
   const MAX_EXPORT: u64 = 32 * 1024 * 1024;
   let _source = crate::file_guard(path)
      .map_err(|_| BAD_EXPORT)?
      .ok_or(BAD_EXPORT)?;
   let input = File::open(path).map_err(|_| BAD_EXPORT)?;
   if input.metadata().map_err(|_| BAD_EXPORT)?.len() > MAX_EXPORT {
      return Err(BAD_EXPORT);
   }
   let mut bytes = Vec::new();
   io::Read::read_to_end(&mut io::Read::take(input, MAX_EXPORT + 1), &mut bytes)
      .map_err(|_| BAD_EXPORT)?;
   if u64::try_from(bytes.len()).map_err(|_| BAD_EXPORT)? > MAX_EXPORT {
      return Err(BAD_EXPORT);
   }
   let settings = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
      .map_err(|_| BAD_EXPORT)?;
   let values = testcord::supported(&settings).ok_or(BAD_EXPORT)?;
   let count = values
      .values()
      .filter_map(serde_json::Value::as_object)
      .map(serde_json::Map::len)
      .sum();
   if !apply {
      return Ok(count);
   }
   if number == 1 {
      let _guard = profiles::main_write_lock(base, Duration::ZERO)?;
      let main = main_origin(base, 1)?;
      if !plain(&main.data, true)? {
         return Err(PROFILE);
      }
      for name in [crate::DATA, crate::LEGACY_DATA] {
         plain(&main.data.join(name), true)?;
      }
      let dest = crate::data_dir(&main.data);
      if !plain(&dest, true)? {
         return Err(PROFILE);
      }
      let snapshot = windows::Snapshot::capture()?;
      snapshot.require_readable_images()?;
      if snapshot.uses_main(&main)
         || snapshot.launcher(&base.join(HOME).join(LAUNCHER))
         || snapshot.launcher(&base.join(crate::LEGACY_HOME).join(crate::LEGACY_LAUNCHER))
      {
         return Err(BUSY);
      }
      appearance::import_panel(&dest, &values, &settings)?;
   } else {
      with_closed_peer(base, number, |dest| {
         appearance::import_panel(dest, &values, &settings)
      })?;
   }
   Ok(count)
}

/// Keep the creation lock until the native client owns a window. The launcher
/// itself normally returns before Phoenix has finished initialising.
pub fn open(prepare_only: bool) -> Result<()> {
   open_profile(Some(2), prepare_only)
}

/// Reuse a named native profile or allocate a new one with `None`.
/// The existing Start menu shortcut still selects profile two.
pub fn open_profile(number: Option<u32>, prepare_only: bool) -> Result<()> {
   open_numbered(number, prepare_only).map(drop)
}

/// Return the exact profile reserved under the launch lock, even when a
/// gap in the profile numbers was reused.
pub fn open_numbered(number: Option<u32>, prepare_only: bool) -> Result<u32> {
   open_tracked(number, prepare_only, &mut None)
}

/// Report the reserved slot even when preparation or startup fails.
/// This lets the manager retry the same profile instead of allocating another.
pub fn open_tracked(
   number: Option<u32>,
   prepare_only: bool,
   reserved: &mut Option<ProfileKey>,
) -> Result<u32> {
   *reserved = None;
   let (base, current) = profiles::context()?;
   if number == Some(current) {
      return Err(BUSY);
   }
   let Some(mut target) = prepare_or_reopen(&base, current, number, !prepare_only, reserved)?
   else {
      return number.ok_or(PROFILE);
   };
   if prepare_only {
      return Ok(target.number);
   }
   let mut child = target.command.spawn().map_err(|_| START)?;
   // The new launcher takes this lock for its own writes. Keep the separate
   // launch lock through readiness so the manager cannot prepare twice.
   drop(target.write_guard);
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
         return Ok(target.number);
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

   const EXE: &str = "DiscordDevelopment.exe";

   pub(super) struct Fixture(pub(super) PathBuf);
   impl Fixture {
      pub(super) fn new() -> Self {
         static COUNT: AtomicUsize = AtomicUsize::new(0);
         let n = COUNT.fetch_add(1, Ordering::Relaxed);
         let dir = env::temp_dir().join(format!("hc pair {} {n}", std::process::id()));
         fs::create_dir(&dir).unwrap();
         let app = dir.join("DiscordPhoenix/app");
         fs::create_dir_all(&app).unwrap();
         for name in [EXE, "discord_media.exe"] {
            fs::write(app.join(name), b"program").unwrap();
         }
         fs::write(
            app.join(PACKAGING),
            br#"{"runtime_executable":"DiscordDevelopment.exe"}"#,
         )
         .unwrap();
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
   fn setup_cannot_split_a_release_between_clients() {
      use std::os::windows::fs::OpenOptionsExt as _;

      let fixture = Fixture::new();
      let local = &fixture.0;
      let begin_setup = || {
         OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(local.join(crate::SETUP_LOCK))
      };
      let first = stable_install(local).unwrap();
      let second = stable_install(local).unwrap();
      drop(first);
      assert!(begin_setup().is_err());
      drop(second);
      let setup = begin_setup().unwrap();
      fs::write(local.join(HOME).join("phoenix.dll"), b"new release").unwrap();
      assert!(matches!(prepare(local), Err(SETUP_BUSY)));
      assert!(!local.join(profiles::PROFILES).exists());
      fs::write(local.join(HOME).join(LAUNCHER), b"new release").unwrap();
      drop(setup);
      let prepared = prepare(local).unwrap();
      for file in [
         prepared.expected_runtime,
         PathBuf::from(prepared.command.get_program()),
      ] {
         assert_eq!(fs::read(file).unwrap(), b"new release");
      }
   }

   #[test]
   fn failed_new_client_retains_the_reserved_number_for_retry() {
      let f = Fixture::new();
      let home = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir(&home).unwrap();
      fs::write(home.join("plugins.json"), b"{").unwrap();
      let mut reserved = None;
      assert!(prepare_or_reopen(&f.0, 1, None, false, &mut reserved).is_err());
      let original = reserved.unwrap();
      assert_eq!(original.number(), 2);
      fs::write(home.join("plugins.json"), b"{}").unwrap();
      let retry = prepare_or_reopen(&f.0, 1, Some(original.number()), false, &mut reserved)
         .unwrap()
         .unwrap();
      assert_eq!(retry.number, 2);
      assert_eq!(reserved, Some(original));
      drop(retry);
      let next = prepare_or_reopen(&f.0, 1, None, false, &mut reserved)
         .unwrap()
         .unwrap();
      assert_eq!(next.number, 3);
      assert_ne!(reserved, Some(original));
   }

   #[test]
   fn show_refuses_a_stale_tray_row_without_preparing_another_client() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let image = prep.image.clone();
      let number = prep.number;
      drop(prep);
      fs::write(&image, b"old private program").unwrap();
      for action in [WindowAction::Show, WindowAction::Switch] {
         assert!(show_existing(&f.0, number, action).unwrap_err().contains("closed"));
      }
      assert_eq!(fs::read(image).unwrap(), b"old private program");
      assert!(show_existing(&f.0, 1, WindowAction::Show).is_err());
      assert!(show_existing(&f.0, 999, WindowAction::Switch).is_err());
   }

   #[test]
   fn visibility_only_import_preserves_local_settings_and_has_no_panel_side_effects() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let dest = prep.data.join("halocord/plugins.json");
      drop(prep);
      let export = f.0.join("shortcuts.json");
      fs::write(&export, br#"{"settings":{"plugins":{"FollowUser":{"showPanelButton":false,"account":"private"},"StreamProof":{"location":"headerbar"},"StereoMode":{"enabled":true}}}}"#).unwrap();
      let local = br#"{"disabled":["hc-follow-user"],"settings":{"hc-follow-user":{"showPanelButton":true,"custom":true}}}"#;
      fs::write(&dest, local).unwrap();
      assert_eq!(import_from(&f.0, &export, 2, false), Ok(3));
      assert_eq!(fs::read(&dest).unwrap(), local);
      for _ in 0..2 {
         assert_eq!(import_from(&f.0, &export, 2, true), Ok(3));
         let after: serde_json::Value = serde_json::from_slice(&fs::read(&dest).unwrap()).unwrap();
         assert_eq!(
            after,
            serde_json::json!({
               "disabled":["hc-follow-user"],
               "settings":{
                  "hc-follow-user":{"showPanelButton":false,"custom":true},
                  "hc-halo-stream-proof":{"headerShield":true,"showAccountShortcut":false}
               }
            })
         );
         assert_eq!(
            fs::read(dest.with_added_extension("bak-before-testcord")).unwrap(),
            local
         );
      }
   }

   #[test]
   fn settings_snapshot_blocks_writes_only_until_the_bytes_are_read() {
      let f = Fixture::new();
      let home = f.0.join("DiscordPhoenix/sunbird");
      let writer = save_signal(&home).unwrap();
      with_saved(&home, || {
         assert!(matches!(writer.try_lock_shared(), Err(fs::TryLockError::WouldBlock)));
         Ok(())
      }).unwrap();
      writer.try_lock_shared().unwrap();
      assert_eq!(with_saved(&home, || Ok(())), Err(PENDING));
      writer.unlock().unwrap();
      assert_eq!(with_saved::<()>(&home, || Err(COPY)), Err(COPY));
      writer.try_lock_shared().unwrap();
   }

   #[test]
   fn child_start_waits_for_saved_main_choices_including_window_appearance() {
      let f = Fixture::new();
      let home = f.0.join("DiscordPhoenix/halocord");
      let second = prepare(&f.0).unwrap().data;
      let signal = save_signal(&home).unwrap();
      signal.try_lock_shared().unwrap();
      // Already initialised profiles are independent. Opening them does not
      // read the main profile or wait for its writes.
      assert_eq!(prepare(&f.0).unwrap().data, second);
      let mut reserved = None;
      assert_eq!(
         prepare_or_reopen(&f.0, 1, None, false, &mut reserved).err(),
         Some(PENDING)
      );
      assert_eq!(reserved.map(ProfileKey::number), Some(3));
      assert_eq!(copy_panel_from(&f.0, 2), Err(PENDING));
      fs::write(home.join("window.conf"), b"strength=47\n").unwrap();
      signal.unlock().unwrap();
      let profile = prepare_or_reopen(&f.0, 1, reserved.map(ProfileKey::number), false, &mut None)
         .unwrap()
         .unwrap();
      let saved = fs::read_to_string(profile.data.join(crate::DATA).join("window.conf")).unwrap();
      assert!(saved.lines().any(|line| line == "strength=47"));
   }

   #[test]
   fn main_import_requires_the_launch_lock_and_never_replaces_unrelated_keys() {
      let f = Fixture::new();
      let main = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(&main).unwrap();
      let dest = main.join("plugins.json");
      let initial = br#"{"settings":{"hc-panel-layout":{"buttonShortcuts":"hc-random-voice=Alt+R, hc-stereo-loader=Alt+T"}}}"#;
      fs::write(&dest, initial).unwrap();
      let export = f.0.join("buttons.json");
      fs::write(
         &export,
         br#"{"buttonConfigs":{"Random Voice":{"keybind":""}}}"#,
      )
      .unwrap();
      let guard = profiles::main_write_lock(&f.0, Duration::ZERO).unwrap();
      assert_eq!(import_from(&f.0, &export, 1, false), Ok(1));
      assert_eq!(import_from(&f.0, &export, 1, true), Err(BUSY));
      assert_eq!(fs::read(&dest).unwrap(), initial);
      drop(guard);
      assert_eq!(import_from(&f.0, &export, 1, true), Ok(1));
      let saved = fs::read(&dest).unwrap();
      let value: serde_json::Value = serde_json::from_slice(&saved).unwrap();
      assert_eq!(
         value["settings"]["hc-panel-layout"]["buttonShortcuts"],
         "hc-stereo-loader=Alt+T"
      );
      fs::write(
         &export,
         br#"{"buttonConfigs":{"Random Voice":{"keybind":"Alt+T"}}}"#,
      )
      .unwrap();
      assert_eq!(import_from(&f.0, &export, 1, true), Ok(1));
      assert_eq!(fs::read(&dest).unwrap(), saved);
   }

   #[test]
   fn testcord_preview_and_apply_keep_other_settings_and_never_switch_plugins_on() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let dest = prep.data.join("halocord/plugins.json");
      let main = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(&main).unwrap();
      let export = f.0.join("testcord.json");
      fs::write(&export,br#"{"settings":{"plugins":{"PanelLayout":{"iconSize":22,"other":"private","userPanelLayout":"grid2"}}},"DataStore":"private"}"#).unwrap();
      let local=br#"{"disabled":["hc-panel-layout"],"settings":{"other":{"order":5},"hc-panel-layout":{"buttonGap":5}}}"#;
      fs::write(&dest, local).unwrap();
      assert_eq!(import_from(&f.0, &export, 2, false), Ok(2));
      assert_eq!(import_from(&f.0, &export, 2, true), Err(BUSY));
      assert_eq!(fs::read(&dest).unwrap(), local);
      drop(prep);
      for _ in 0..2 {
         assert_eq!(import_from(&f.0, &export, 2, true), Ok(2));
      }
      let read = |file: &Path| {
         serde_json::from_slice::<serde_json::Value>(&fs::read(file).unwrap()).unwrap()
      };
      assert_eq!(
         read(&dest),
         serde_json::json!({"disabled":["hc-panel-layout"],"settings":{"other":{"order":5},"hc-panel-layout":{"buttonGap":5,"iconSize":22,"userPanelLayout":"grid2"}}})
      );
      assert_eq!(
         fs::read(dest.with_added_extension("bak-before-testcord")).unwrap(),
         local
      );
      assert!(!main.join("plugins.json").exists());
      assert_eq!(import_from(&f.0, &export, 1, true), Ok(2));
      assert_eq!(
         read(&main.join("plugins.json")),
         serde_json::json!({"settings":{"hc-panel-layout":{"iconSize":22,"userPanelLayout":"grid2"}}})
      );
      fs::write(&export, b"{}").unwrap();
      assert!(import_from(&f.0, &export, 2, true).is_err());
   }

   #[test]
   fn linked_native_consent_or_session_cannot_cross_profiles() {
      let f = Fixture::new();
      let data = prepare(&f.0).unwrap().data;
      let outside = f.0.join("other.json");
      fs::write(&outside, b"{}").unwrap();
      for file in ["halocord/native.json", "session.json", "accounts.json"] {
         let dest = data.join(file);
         fs::hard_link(&outside, &dest).unwrap();
         assert_eq!(prepare(&f.0).err(), Some(PROFILE), "{file}");
         fs::remove_file(dest).unwrap();
      }
      assert_eq!(fs::read(outside).unwrap(), b"{}");
   }

   #[test]
   fn failed_private_migration_blocks_start_and_is_retryable() {
      let f = Fixture::new();
      let data = prepare(&f.0).unwrap().data;
      let old = data.join("sunbird");
      fs::create_dir(&old).unwrap();
      let approved = f.0.join("outside.json");
      fs::write(&approved, b"{}").unwrap();
      let linked = old.join("native.json");
      fs::hard_link(&approved, &linked).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(PROFILE));
      assert_eq!(crate::data_dir(&data), old);
      assert!(!data.join("halocord/native.json").exists());
      fs::remove_file(linked).unwrap();
      drop(prepare(&f.0).unwrap());
      assert_eq!(crate::data_dir(&data), data.join("halocord"));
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
   fn runtime_source_supports_home_companion_and_legacy_sunbird_fallback() {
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
      let legacy = f.0.join(crate::LEGACY_HOME);
      fs::rename(runtime, &legacy).unwrap();
      let fallback = prepare(&f.0).unwrap();
      assert!(
         fallback
            .data
            .parent()
            .unwrap()
            .join(HOME)
            .join("phoenix.dll")
            .is_file()
      );
      drop(fallback);
      fs::remove_file(legacy.join(LAUNCHER)).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(INSTALL));
   }

   #[test]
   fn opens_rollback_packages_and_removes_stale_program_names() {
      let f = Fixture::new();
      let app = f.0.join("DiscordPhoenix/app");
      let first = prepare(&f.0).unwrap();
      let private = first.image.parent().unwrap().to_owned();
      drop(first);
      fs::remove_file(app.join(PACKAGING)).unwrap();
      fs::rename(app.join(EXE), app.join("Discord.exe")).unwrap();
      let rollback = prepare(&f.0).unwrap();
      assert_eq!(rollback.image, private.join("Discord.exe"));
      assert!(rollback.image.is_file());
      assert!(!private.join(EXE).exists());
      assert!(!private.join(PACKAGING).exists());
   }

   #[test]
   fn only_packaged_allowlisted_executables_can_open() {
      let f = Fixture::new();
      let app = f.0.join("DiscordPhoenix/app");
      fs::write(app.join("Other.exe"), b"unrecognised fixture").unwrap();
      for name in [
         "Other.exe",
         "../DiscordDevelopment.exe",
         "DiscordDevelopment.exe:other",
      ] {
         fs::write(
            app.join(PACKAGING),
            format!(r#"{{"runtime_executable":"{name}"}}"#),
         )
         .unwrap();
         assert_eq!(prepare(&f.0).err(), Some(INSTALL));
      }
      assert!(!f.0.join("HaloCordProfiles").exists());
      fs::write(app.join("Discord.exe"), b"previous fixture").unwrap();
      fs::write(
         app.join(PACKAGING),
         br#"{"runtime_executable":"Discord.exe"}"#,
      )
      .unwrap();
      let prepared = prepare(&f.0).unwrap();
      assert_eq!(prepared.image.file_name().unwrap(), "Discord.exe");
      assert!(!prepared.image.with_file_name(EXE).exists());
   }

   #[test]
   fn two_setup_windows_cannot_launch_concurrently_or_block_the_child() {
      let f = Fixture::new();
      let first = begin_setup_open(&f.0).unwrap();
      assert_eq!(begin_setup_open(&f.0).err(), Some(BUSY));
      assert!(profiles::main_write_lock(&f.0, Duration::ZERO).is_ok());
      drop(first);
      assert!(begin_setup_open(&f.0).is_ok());
   }

   #[test]
   fn no_mixed_release_while_main_launcher_replaces_the_runtime() {
      let f = Fixture::new();
      drop(prepare(&f.0).unwrap());
      let write = profiles::main_write_lock(&f.0, Duration::ZERO).unwrap();
      fs::write(f.0.join(HOME).join("phoenix.dll"), b"upgrade").unwrap();
      assert_eq!(prepare(&f.0).err(), Some(BUSY));
      fs::write(f.0.join(HOME).join("version.txt"), b"new").unwrap();
      drop(write);
      let read = profiles::main_read_lock(&f.0).unwrap();
      let prepared = prepare(&f.0).unwrap();
      let runtime = prepared.data.parent().unwrap().join(HOME);
      assert_eq!(fs::read(runtime.join("phoenix.dll")).unwrap(), b"upgrade");
      assert_eq!(fs::read(runtime.join("version.txt")).unwrap(), b"new");
      assert_eq!(
         profiles::main_write_lock(&f.0, Duration::ZERO).err(),
         Some(BUSY)
      );
      drop(read);
      assert!(profiles::main_write_lock(&f.0, Duration::ZERO).is_ok());
   }

   #[test]
   fn copy_and_prepare_refuse_a_launcher_write_lock() {
      let f = Fixture::new();
      drop(prepare(&f.0).unwrap());
      let (root, manager_guard) = profiles::existing(&f.0, 2).unwrap();
      drop(manager_guard);
      let _launcher_guard = profiles::write_lock(&root, Duration::ZERO).unwrap();
      assert_eq!(copy_panel_from(&f.0, 2), Err(BUSY));
      assert_eq!(prepare(&f.0).err(), Some(BUSY));
   }
}
