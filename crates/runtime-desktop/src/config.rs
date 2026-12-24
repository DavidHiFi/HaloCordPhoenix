//! `launcher.conf` in Sunbird's home: `key=value` lines that the launchers
//! read too (`crates/inject`, `scripts/sunbird-{linux,macos}.sh`), so it stays
//! plain enough for `/bin/sh` and needs no parser crate there.

use std::{
   path::PathBuf,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phoenix_runtime::update::Channel;
use phoenix_ui_desktop::Autostart;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// The launcher.conf keys are flags by design, apart from the channel; the
// launchers read them as plain booleans.
#[expect(clippy::struct_excessive_bools, reason = "the config's keys are flags")]
pub struct LauncherConfig {
   /// The first-launch modal was answered or dismissed.
   pub onboarded:           bool,
   /// The OS starts Sunbird's launcher at login.
   pub auto_start:          bool,
   /// Windows opens Discord in the tray at login.
   pub start_minimized:     bool,
   /// Checks plugins on launch, and HaloCord through Setup when Setup
   /// installed it (`windows_updates`). The site's loader, upstream's, is
   /// never taken in HaloCord's place (`halocord_paths::upstream_updates`).
   pub auto_update:         bool,
   /// HaloCord downloads, checks and installs its own new builds.
   pub auto_install:        bool,
   /// HaloCord restarts Discord to finish an installed update once no call
   /// or stream is running.
   pub auto_restart:        bool,
   /// The loader rewrites `build_expiry`'s state so the build never reads
   /// as expired. On by default; an alpha install outlives its build stamp.
   pub patch_build_expiry:  bool,
   /// Unlocks unsupported developer tools (like installing any Discord build
   /// from manifests on Windows) and marks `/debug` reports accordingly.
   pub developer_mode:      bool,
   /// Keeps Discord on the build `web/discord.json` pins: the Developer Mode
   /// manifest picker won't install a newer build, which Sunbird's hooks
   /// aren't checked against yet. On by default.
   pub hold_discord_at_pin: bool,
   /// Downloads a newer Discord build on start when this loader's own
   /// `web/discord.json` lists it (`discord_pins::built_for`), even with
   /// `auto_update` off; the launcher installs it on the next start.
   pub auto_update_discord: bool,
   /// Starts the debug shell at launch, for holders of the token file only,
   /// so tools reach it without dev tools or `SUNBIRD_DEVTOOLS`.
   pub debug_shell:         bool,
   /// Loads every plugin's native code without asking first (the runtime
   /// reads `native_auto_allow` itself). Off by default.
   pub native_auto_allow:   bool,
   pub developer_mode:     bool,
   /// Sunbird's tray icon (menu bar icon on macOS) shows.
   pub tray_icon:          bool,
   /// Where the launcher fetches the loader from on its next start, which
   /// the runtime's update checks follow from then on.
   pub channel:             Channel,
}

impl Default for LauncherConfig {
   fn default() -> Self {
      Self {
         onboarded:           false,
         auto_start:          true,
         start_minimized:     false,
         auto_update:         true,
         auto_install:        true,
         auto_restart:        true,
         patch_build_expiry:  true,
         developer_mode:      false,
         hold_discord_at_pin: true,
         auto_update_discord: true,
         debug_shell:         false,
         native_auto_allow:   false,
         tray_icon:           true,
         channel:             Channel::Stable,
      }
   }
}

impl LauncherConfig {
   /// Reads `text`, keeping the default for every key it lacks or can't read.
   #[must_use]
   pub fn parse(text: &str) -> Self {
      let mut config = Self::default();
      for line in text.lines() {
         let Some((key, value)) = line.split_once('=') else {
            continue;
         };
         if key.trim() == "channel" {
            config.channel = Channel::parse(value).unwrap_or_default();
            continue;
         }
         let value = match value.trim() {
            "true" => true,
            "false" => false,
            _ => continue,
         };
         match key.trim() {
            "onboarded" => config.onboarded = value,
            "auto_start" => config.auto_start = value,
            "start_minimized" => config.start_minimized = value,
            "auto_update" => config.auto_update = value,
            "halocord_auto_install" => config.auto_install = value,
            "halocord_auto_restart" => config.auto_restart = value,
            "patch_build_expiry" => config.patch_build_expiry = value,
            "developer_mode" => config.developer_mode = value,
            "hold_discord_at_pin" => config.hold_discord_at_pin = value,
            "auto_update_discord" => config.auto_update_discord = value,
            "debug_shell" => config.debug_shell = value,
            "native_auto_allow" => config.native_auto_allow = value,
            "tray_icon" => config.tray_icon = value,
            _ => {},
         }
      }
      config
   }

   #[must_use]
   pub fn render(self) -> String {
      let mut text = String::new();
      for (key, value) in [
         ("onboarded", self.onboarded),
         ("auto_start", self.auto_start),
         ("start_minimized", self.start_minimized),
         ("auto_update", self.auto_update),
         ("halocord_auto_install", self.auto_install),
         ("halocord_auto_restart", self.auto_restart),
         ("patch_build_expiry", self.patch_build_expiry),
         ("developer_mode", self.developer_mode),
         ("hold_discord_at_pin", self.hold_discord_at_pin),
         ("auto_update_discord", self.auto_update_discord),
         ("debug_shell", self.debug_shell),
         ("native_auto_allow", self.native_auto_allow),
         ("tray_icon", self.tray_icon),
      ] {
         text.push_str(key);
         text.push('=');
         text.push_str(if value { "true" } else { "false" });
         text.push('\n');
      }
      text.push_str("channel=");
      text.push_str(self.channel.name());
      text.push('\n');
      text
   }

   const fn autostart(self) -> Autostart {
      match (self.auto_start, self.start_minimized) {
         (false, _) => Autostart::Disabled,
         (true, false) => Autostart::Normal,
         (true, true) => Autostart::Minimized,
      }
   }
}

fn path() -> Option<PathBuf> {
   phoenix_runtime::state().map(|state| state.home.join("launcher.conf"))
}

/// The config in `home`, for the startup paths that run before the runtime's
/// state exists: the defaults when no config exists yet, `None` when one
/// exists but cannot be read.
#[must_use]
pub fn read(home: &std::path::Path) -> Option<LauncherConfig> {
   match std::fs::read_to_string(home.join("launcher.conf")) {
      Ok(text) => Some(LauncherConfig::parse(&text)),
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(LauncherConfig::default()),
      Err(_) => None,
   }
}

/// The file as last read or written, since the settings page reads it every
/// frame.
static CURRENT: Mutex<Option<LauncherConfig>> = Mutex::new(None);

/// Keeps config and login entry writes in order across save workers.
static SAVE: Mutex<()> = Mutex::new(());

/// Set when the config file exists but could not be read, so save refuses to
/// overwrite a file whose contents were never seen.
static UNREADABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The saved config, or the defaults when there is none yet.
pub fn load() -> LauncherConfig {
   *CURRENT
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .get_or_insert_with(load_from_disk)
}

fn load_from_disk() -> LauncherConfig {
   path().map_or_else(LauncherConfig::default, |path| {
      match std::fs::read_to_string(&path) {
         Ok(text) => LauncherConfig::parse(&text),
         Err(err) if err.kind() == std::io::ErrorKind::NotFound => LauncherConfig::default(),
         Err(err) => {
            log::warn!("launcher.conf could not be read: {err}");
            UNREADABLE.store(true, std::sync::atomic::Ordering::Relaxed);
            LauncherConfig::default()
         },
      }
   })
}

/// Changes the config [`load`] returns from now on, without saving it.
pub fn update(change: impl FnOnce(&mut LauncherConfig)) {
   let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
   change(current.get_or_insert_with(load_from_disk));
}

/// Writes the current config and updates the OS login entry to match it.
fn save() -> Result<(), String> {
   let _writing = SAVE.lock().unwrap_or_else(PoisonError::into_inner);
   let config = write()?;
   phoenix_ui_desktop::set_autostart(config.autostart()).map_err(|err| err.to_string())
}

/// Writes the current config and returns it. Callers hold [`SAVE`].
fn write() -> Result<LauncherConfig, String> {
   let config = load();
   if UNREADABLE.load(std::sync::atomic::Ordering::Relaxed) {
      return Err("launcher.conf could not be read, leaving it untouched".to_owned());
   }
   let path = path().ok_or("the runtime has not started")?;
   // Written aside and moved, so a crash mid-write never leaves a partial
   // config a next start would read without its keys.
   let tmp = path.with_extension("conf.tmp");
   std::fs::write(&tmp, config.render())
      .and_then(|()| std::fs::rename(&tmp, &path))
      .map_err(|err| format!("{}: {err}", path.display()))?;
   Ok(config)
}

/// Saves `channel` as the one the launcher starts from next, keeping the
/// old one when it can't be saved. Blocks on the file and login entry.
pub fn save_channel(channel: Channel) -> Result<(), String> {
   let before = load().channel;
   update(|config| config.channel = channel);
   save().inspect_err(|_| update(|config| config.channel = before))?;
   log::info!("update channel: {} from the next start", channel.name());
   Ok(())
}

/// Puts HaloCord's update switches back to their defaults and saves them.
pub fn reset_updates() {
   let defaults = LauncherConfig::default();
   update(|config| {
      config.auto_install = defaults.auto_install;
      config.auto_restart = defaults.auto_restart;
   });
   save_or_report();
}

/// Saves the current config, logging and toasting what failed.
pub fn save_or_report() {
   report(save());
}

/// Saves a switch that leaves the login entry as it is, so an install
/// without the launcher, where that entry can't be written, saves it too.
pub fn save_switch_or_report() {
   let written = {
      let _writing = SAVE.lock().unwrap_or_else(PoisonError::into_inner);
      write().map(drop)
   };
   report(written);
}

fn report(saved: Result<(), String>) {
   if let Err(err) = saved {
      log::warn!("launcher.conf: {err}");
      phoenix_ui_desktop::toast(&format!("Could not save HaloCord's settings: {err}"));
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Channel,
      LauncherConfig,
   };

   #[test]
   fn missing_file_means_defaults() {
      assert_eq!(LauncherConfig::parse(""), LauncherConfig::default());
      let defaults = LauncherConfig::default();
      assert!(
         !defaults.onboarded
            && defaults.auto_start
            && !defaults.start_minimized
            && defaults.auto_update
            && defaults.auto_install
            && defaults.auto_restart
            && defaults.patch_build_expiry
            && !defaults.developer_mode
            && defaults.hold_discord_at_pin
            && defaults.auto_update_discord
            && !defaults.debug_shell
            && !defaults.native_auto_allow
            && defaults.tray_icon
            && defaults.channel == Channel::Stable
      );
   }

   #[test]
   fn round_trips_and_skips_junk() {
      let config = LauncherConfig {
         onboarded:           true,
         auto_start:          false,
         start_minimized:     true,
         auto_update:         true,
         auto_install:        false,
         auto_restart:        false,
         patch_build_expiry:  false,
         developer_mode:      true,
         hold_discord_at_pin: false,
         auto_update_discord: false,
         debug_shell:         true,
         native_auto_allow:   true,
         tray_icon:           false,
         channel:             Channel::Prerelease,
      };
      assert_eq!(LauncherConfig::parse(&config.render()), config);
      let parsed = LauncherConfig::parse(
         "# comment\r\nauto_update = false\r\nonboarded=yes\nother=true\nauto_start\n",
      );
      assert_eq!(parsed, LauncherConfig {
         auto_update: false,
         ..LauncherConfig::default()
      });
      let held = LauncherConfig::parse("halocord_auto_install=false\nhalocord_auto_restart=false\n");
      assert!(!held.auto_install && !held.auto_restart);
      assert!(LauncherConfig::parse("debug_shell=true\n").debug_shell);
      assert!(!LauncherConfig::parse("debug_shell=1\n").debug_shell);
      assert_eq!(
         LauncherConfig::parse("channel = prerelease\r\n").channel,
         Channel::Prerelease
      );
      assert_eq!(
         LauncherConfig::parse("channel=nightly\n").channel,
         Channel::Stable
      );
   }
}
