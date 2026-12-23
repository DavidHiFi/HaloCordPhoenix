//! HaloCord's own loader updates. HaloCord publishes each build to a feed
//! (`halocord-update.json`: build, url, sha256, size). This checks the feed in
//! the background, downloads a newer build, checks its size, hash and build
//! marker, keeps the running loader as `phoenix.dll.rollback`, swaps the new
//! one in, and restarts Discord through the launcher once no call or stream
//! is running, after a short notice. The site's loader is upstream's and is
//! never taken (`lib.rs`'s `loader_updates`).
//!
//! `halocord-feed.txt` in HaloCord's home names another feed, a URL or a
//! local path, for test builds.

use std::{
   path::Path,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use sha2::{
   Digest as _,
   Sha256,
};

/// This build, as `crates/runtime-desktop/build.rs` stamped it.
pub const BUILD: &str = env!("HALOCORD_BUILD");

/// Where the publish script reads the build back from a loader.
#[used]
static MARKER: &str = concat!("halocord-build:", env!("HALOCORD_BUILD"), ";");

/// HaloCord's published builds.
const FEED: &str =
   "https://github.com/DavidHiFi/HaloCordPhoenix/releases/latest/download/halocord-update.json";
/// A feed of its own, in HaloCord's home, for test channels.
const FEED_FILE: &str = "halocord-feed.txt";
/// Beside the loader: the update the last install made, for the next start.
const RECORD: &str = "halocord-update.txt";
/// Beside the loader: the loader the last update replaced.
const ROLLBACK: &str = "phoenix.dll.rollback";

/// Leaves Discord's start alone before the first check.
const FIRST_CHECK: Duration = Duration::from_secs(90);
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How often a waiting restart asks whether the call ended.
const CALL_POLL: Duration = Duration::from_secs(15);
/// How long the restart notice shows before Discord restarts.
const COUNTDOWN: Duration = Duration::from_secs(10);

/// One published build.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Feed {
   pub build:  String,
   /// Absolute, or relative to the feed.
   pub url:    String,
   pub sha256: String,
   pub size:   u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
   Unchecked,
   Checking,
   Current,
   /// Newer than this build, waiting for a press (automatic installs off, or
   /// rolled back from it).
   Available(Feed),
   Downloading(String),
   /// Swapped in, waiting for Discord to restart.
   Installed(String),
   /// Rolled back to the loader an update replaced.
   RolledBack,
   Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Unchecked);
/// A check or install runs.
static BUSY: AtomicBool = AtomicBool::new(false);
/// A restart waits for the call to end.
static WAITING: AtomicBool = AtomicBool::new(false);
/// The waiting restart last saw a call or stream.
static IN_CALL: AtomicBool = AtomicBool::new(false);
/// Later was pressed on the restart notice: no automatic restart this run.
static HELD: AtomicBool = AtomicBool::new(false);
/// Restart now was pressed on the restart notice.
static NOW: AtomicBool = AtomicBool::new(false);

pub fn state() -> State {
   STATE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set(state: State) {
   *STATE.lock().unwrap_or_else(PoisonError::into_inner) = state;
   crate::settings::refresh();
}

/// Whether an installed update waits for a call or stream to end.
pub fn waiting_for_call() -> bool {
   WAITING.load(Ordering::Relaxed) && IN_CALL.load(Ordering::Relaxed)
}

/// Whether an update left a loader to roll back to.
pub fn can_roll_back() -> bool {
   crate::managed::managed().is_some_and(|dest| dest.with_file_name(ROLLBACK).is_file())
}

/// The numeric part of a build, `202612181015` of `202612181015-0c6291bf`.
fn rank(build: &str) -> Option<u64> {
   let digits = build.split('-').next()?;
   (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
      .then(|| digits.parse().ok())
      .flatten()
}

/// Whether `feed` is a later build than `running`.
fn newer(feed: &str, running: &str) -> bool {
   match (rank(feed), rank(running)) {
      (Some(feed), Some(running)) => feed > running,
      _ => false,
   }
}

/// A build as people read it: `18 Dec 2026, 10:15 UTC`.
pub fn describe(build: &str) -> String {
   const MONTHS: [&str; 12] = [
      "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
   ];
   let Some(digits) = build.split('-').next().filter(|digits| digits.len() == 12) else {
      return build.to_owned();
   };
   let part = |range: std::ops::Range<usize>| digits.get(range).and_then(|s| s.parse::<usize>().ok());
   match (part(0..4), part(4..6), part(6..8), digits.get(8..10), digits.get(10..12)) {
      (Some(year), Some(month @ 1..=12), Some(day), Some(hour), Some(minute)) => {
         format!("{day} {} {year}, {hour}:{minute} UTC", MONTHS[month - 1])
      },
      _ => build.to_owned(),
   }
}

/// The feed to read: `halocord-feed.txt`'s first line when there is one.
fn source() -> String {
   phoenix_runtime::state()
      .and_then(|state| std::fs::read_to_string(state.home.join(FEED_FILE)).ok())
      .and_then(|text| {
         text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
      })
      .unwrap_or_else(|| FEED.to_owned())
}

fn is_web(source: &str) -> bool {
   source.starts_with("https://") || source.starts_with("http://")
}

/// `source`'s bytes, from the web or a local file.
fn read(source: &str) -> Result<Vec<u8>, Missing> {
   if is_web(source) {
      return phoenix_runtime::fetch::get(source).map_err(|err| {
         match err {
            phoenix_runtime::fetch::FetchError::Status { status: 404, .. } => Missing::Nothing,
            err => Missing::Failed(err.to_string()),
         }
      });
   }
   std::fs::read(source).map_err(|err| {
      if err.kind() == std::io::ErrorKind::NotFound {
         Missing::Nothing
      } else {
         Missing::Failed(format!("{source}: {err}"))
      }
   })
}

enum Missing {
   /// Nothing published there yet.
   Nothing,
   Failed(String),
}

/// `url` from the feed at `source`, made absolute.
fn resolve(source: &str, url: &str) -> String {
   if is_web(url) || Path::new(url).is_absolute() {
      return url.to_owned();
   }
   let base = source.rfind(['/', '\\']).map_or("", |end| &source[..=end]);
   format!("{base}{url}")
}

fn parse_feed(bytes: &[u8]) -> Result<Feed, String> {
   let feed: Feed =
      serde_json::from_slice(bytes).map_err(|err| format!("the update feed is not valid: {err}"))?;
   if rank(&feed.build).is_none() {
      return Err(format!("the update feed names no build ({:?})", feed.build));
   }
   if feed.sha256.len() != 64 || !feed.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
      return Err("the update feed has no SHA-256".to_owned());
   }
   Ok(feed)
}

/// Checks a download against its feed entry: size, hash, a Windows binary,
/// and the build marker the feed promises.
fn verify(bytes: &[u8], feed: &Feed) -> Result<(), String> {
   if bytes.len() as u64 != feed.size {
      return Err(format!(
         "the download is {} bytes, the feed says {}",
         bytes.len(),
         feed.size
      ));
   }
   let hash = phoenix_runtime::hex(&Sha256::digest(bytes));
   if !hash.eq_ignore_ascii_case(&feed.sha256) {
      return Err("the download's SHA-256 does not match the feed".to_owned());
   }
   if !bytes.starts_with(b"MZ") {
      return Err("the download is not a Windows loader".to_owned());
   }
   let marker = format!("halocord-build:{};", feed.build);
   if !contains(bytes, marker.as_bytes()) {
      return Err(format!("the download is not HaloCord build {}", feed.build));
   }
   Ok(())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
   haystack.windows(needle.len()).any(|window| window == needle)
}

/// The `phoenix-version:` marker the launcher's `version.txt` records.
fn phoenix_version(bytes: &[u8]) -> Option<String> {
   marker(bytes, b"phoenix-version:")
}

/// The value after `key` up to its `;`. The key's text also sits in other
/// strings (format pieces, log lines), so this skips every hit whose value
/// isn't a plain version-like word.
fn marker(bytes: &[u8], key: &[u8]) -> Option<String> {
   let mut from = 0;
   while let Some(hit) = bytes.get(from..)?.windows(key.len()).position(|window| window == key) {
      let start = from + hit + key.len();
      from = start;
      let rest = &bytes[start..(start + 64).min(bytes.len())];
      let Some(end) = rest.iter().position(|&byte| byte == b';') else {
         continue;
      };
      let value = &rest[..end];
      if !value.is_empty()
         && value
            .iter()
            .all(|&byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
      {
         return std::str::from_utf8(value).ok().map(str::to_owned);
      }
   }
   None
}

/// The launcher's own loader, the only one an update replaces.
fn dest() -> Result<&'static Path, String> {
   crate::managed::managed()
      .ok_or_else(|| "this HaloCord was not installed by its launcher, so it is left alone".to_owned())
}

/// `key=value` lines of the record beside the loader.
fn record_value(dest: &Path, key: &str) -> Option<String> {
   let text = std::fs::read_to_string(dest.with_file_name(RECORD)).ok()?;
   text.lines().find_map(|line| {
      let (name, value) = line.split_once('=')?;
      (name.trim() == key).then(|| value.trim().to_owned())
   })
}

fn write_record(dest: &Path, lines: &[(&str, &str)]) {
   let path = dest.with_file_name(RECORD);
   let text: String = lines
      .iter()
      .map(|(key, value)| format!("{key}={value}\n"))
      .collect();
   if let Err(err) = std::fs::write(&path, text) {
      log::warn!("halocord update: write {}: {err}", path.display());
   }
}

/// Starts the background checks, and reports the update the last start
/// installed.
pub fn start() {
   confirm();
   if crate::managed::managed().is_none() {
      log::info!("halocord update: not the launcher's loader, updates are off");
      return;
   }
   if crate::windows_updates::by_setup() {
      log::info!("halocord update: Setup installed this HaloCord and updates it");
      return;
   }
   let spawned = std::thread::Builder::new()
      .name("halocord-update".to_owned())
      .spawn(|| {
         std::thread::sleep(FIRST_CHECK);
         loop {
            check(false);
            std::thread::sleep(EVERY);
         }
      });
   if let Err(err) = spawned {
      log::warn!("halocord update: {err}");
   }
}

/// The update an earlier start installed: this start runs it, or not.
fn confirm() {
   let Ok(dest) = dest() else {
      return;
   };
   let Some(to) = record_value(dest, "to") else {
      return;
   };
   let from = record_value(dest, "from").unwrap_or_default();
   let skip = record_value(dest, "skip");
   if to == BUILD {
      log::info!("halocord update: now on build {BUILD} (was {from})");
      crate::notices::show_when_ready(
         crate::notices::Notice::plain(
            "HaloCord",
            "HaloCord updated",
            Some(&format!("Now on the build from {}.", describe(BUILD))),
         ),
         Duration::from_secs(30),
      );
   } else {
      log::warn!("halocord update: build {to} was installed, but this start runs {BUILD}");
      set(State::Failed(format!(
         "The build from {} was installed, but Discord started the build from {}.",
         describe(&to),
         describe(BUILD)
      )));
   }
   // Only a rollback's skip outlives the start after it.
   match skip {
      Some(skip) => write_record(dest, &[("skip", skip.as_str())]),
      None => {
         let _ = std::fs::remove_file(dest.with_file_name(RECORD));
      },
   }
}

/// Checks the feed: a press (`manual`) toasts what it found. A newer build
/// installs when automatic installs are on, else waits for a press.
pub fn check(manual: bool) {
   if crate::windows_updates::by_setup() {
      if manual {
         crate::windows_updates::manual();
      }
      return;
   }
   if BUSY.swap(true, Ordering::AcqRel) {
      if manual {
         phoenix_ui_desktop::toast("HaloCord is already checking for updates.");
      }
      return;
   }
   run_check(manual);
   BUSY.store(false, Ordering::Release);
   crate::settings::refresh();
}

fn run_check(manual: bool) {
   // One update at a time: the rollback copy stays the build that runs now.
   if matches!(state(), State::Installed(_) | State::RolledBack) {
      if manual {
         phoenix_ui_desktop::toast("An update is installed. Restart Discord to finish it.");
      }
      return;
   }
   set(State::Checking);
   let source = source();
   let feed = match read(&source) {
      Ok(bytes) => parse_feed(&bytes),
      Err(Missing::Nothing) => {
         log::info!("halocord update: nothing published at {source}");
         set(State::Current);
         if manual {
            phoenix_ui_desktop::toast("HaloCord is up to date.");
         }
         return;
      },
      Err(Missing::Failed(err)) => Err(err),
   };
   let feed = match feed {
      Ok(feed) => feed,
      Err(err) => {
         log::info!("halocord update check: {err}");
         set(State::Failed(format!("Could not check for updates: {err}")));
         if manual {
            phoenix_ui_desktop::toast(&format!("Could not check for updates: {err}"));
         }
         return;
      },
   };
   if !newer(&feed.build, BUILD) {
      log::info!("halocord update: up to date ({BUILD}, feed {})", feed.build);
      set(State::Current);
      if manual {
         phoenix_ui_desktop::toast("HaloCord is up to date.");
      }
      return;
   }
   let skipped = dest().ok().and_then(|dest| record_value(dest, "skip"));
   let auto = crate::config::load().auto_install && skipped.as_deref() != Some(feed.build.as_str());
   if !auto {
      log::info!("halocord update: build {} is available", feed.build);
      set(State::Available(feed));
      return;
   }
   let _ = install(&feed, &source);
}

/// Installs the build a press chose, for automatic installs off.
pub fn install_available() {
   let State::Available(feed) = state() else {
      return;
   };
   std::thread::spawn(move || {
      if BUSY.swap(true, Ordering::AcqRel) {
         return;
      }
      let _ = install(&feed, &source());
      BUSY.store(false, Ordering::Release);
      crate::settings::refresh();
   });
}

/// Downloads, checks and swaps in `feed`'s build, keeping the running loader
/// as the rollback copy, then restarts when it is safe.
fn install(feed: &Feed, source: &str) -> Result<(), String> {
   set(State::Downloading(feed.build.clone()));
   let installed = download_and_swap(feed, source);
   match &installed {
      Ok(()) => {
         log::info!("halocord update: installed build {} (was {BUILD})", feed.build);
         set(State::Installed(feed.build.clone()));
         if crate::config::load().auto_restart {
            restart_when_safe();
         } else {
            show_restart_needed();
         }
      },
      Err(err) => {
         log::warn!("halocord update: build {}: {err}", feed.build);
         set(State::Failed(format!("The update did not install: {err}")));
      },
   }
   installed
}

fn download_and_swap(feed: &Feed, source: &str) -> Result<(), String> {
   let dest = dest()?;
   let url = resolve(source, &feed.url);
   let bytes = read(&url).map_err(|missing| {
      match missing {
         Missing::Nothing => format!("{url} is missing"),
         Missing::Failed(err) => err,
      }
   })?;
   verify(&bytes, feed)?;
   let version = phoenix_version(&bytes).ok_or("the download has no loader version")?;
   let rollback = dest.with_file_name(ROLLBACK);
   std::fs::copy(dest, &rollback)
      .map_err(|err| format!("keep {} as {}: {err}", dest.display(), rollback.display()))?;
   crate::recovery::swap(dest, &bytes)?;
   let stamp = dest.with_file_name(crate::managed::STAMP);
   std::fs::write(&stamp, format!("{version}\n"))
      .map_err(|err| format!("write {}: {err}", stamp.display()))?;
   write_record(dest, &[("from", BUILD), ("to", feed.build.as_str())]);
   Ok(())
}

/// Puts back the loader the last update replaced, and holds automatic
/// installs of the build it replaced. Restarts at once: it was pressed.
pub fn roll_back() {
   std::thread::spawn(|| {
      let rolled = dest().and_then(|dest| {
         let rollback = dest.with_file_name(ROLLBACK);
         let bytes = std::fs::read(&rollback)
            .map_err(|err| format!("read {}: {err}", rollback.display()))?;
         if !bytes.starts_with(b"MZ") {
            return Err(format!("{} is not a Windows loader", rollback.display()));
         }
         let current = std::fs::read(dest).map_err(|err| format!("read {}: {err}", dest.display()))?;
         crate::recovery::swap(dest, &bytes)?;
         // The rolled back build stays as the rollback copy, so it can be undone.
         let _ = std::fs::write(&rollback, &current);
         if let Some(version) = phoenix_version(&bytes) {
            let _ = std::fs::write(dest.with_file_name(crate::managed::STAMP), format!("{version}\n"));
         }
         let skip = marker_build(&current).unwrap_or_else(|| BUILD.to_owned());
         write_record(dest, &[("skip", skip.as_str())]);
         Ok(())
      });
      match rolled {
         Ok(()) => {
            log::info!("halocord update: rolled back from build {BUILD}");
            set(State::RolledBack);
            restart_now();
         },
         Err(err) => {
            log::warn!("halocord update: roll back: {err}");
            phoenix_ui_desktop::toast(&format!("Could not roll back: {err}"));
         },
      }
   });
}

/// The `halocord-build:` marker of a loader.
fn marker_build(bytes: &[u8]) -> Option<String> {
   marker(bytes, b"halocord-build:")
}

/// Restarts Discord through the launcher, off the caller's thread.
pub fn restart_now() {
   std::thread::spawn(|| {
      log::info!("halocord update: restarting Discord");
      if let Err(err) = crate::recovery::restart() {
         log::warn!("halocord update: restart: {err}");
         phoenix_ui_desktop::toast(&format!("Could not restart Discord: {err}"));
      }
   });
}

/// Whether a call or stream runs, or that can't be told.
fn in_call() -> bool {
   match phoenix_runtime::discord::command("voice_state", "{}") {
      Ok(reply) => busy_voice(&reply),
      Err(err) => {
         log::info!("halocord update: voice state: {err}");
         true
      },
   }
}

/// A `voice_state` reply in a call (a channel, connected or reconnecting) or
/// streaming. Anything unreadable counts as busy.
fn busy_voice(reply: &str) -> bool {
   let Ok(value) = serde_json::from_str::<serde_json::Value>(reply) else {
      return true;
   };
   let flag = |key: &str| value.get(key).and_then(serde_json::Value::as_bool).unwrap_or(false);
   let channel = value
      .get("channel_id")
      .is_some_and(|id| !id.is_null() && id.as_str() != Some("") && id.as_str() != Some("0"));
   channel || flag("streaming")
}

/// Waits for no call or stream, shows "HaloCord updated, restarting" and
/// restarts. Later on the notice holds it for this run; a call starting
/// during the countdown waits again.
fn restart_when_safe() {
   if WAITING.swap(true, Ordering::AcqRel) {
      return;
   }
   let spawned = std::thread::Builder::new()
      .name("halocord-restart".to_owned())
      .spawn(|| {
         wait_and_restart();
         WAITING.store(false, Ordering::Release);
         IN_CALL.store(false, Ordering::Relaxed);
         crate::settings::refresh();
      });
   if let Err(err) = spawned {
      WAITING.store(false, Ordering::Release);
      log::warn!("halocord update: {err}");
   }
}

fn wait_and_restart() {
   loop {
      if HELD.load(Ordering::Relaxed) || !crate::config::load().auto_restart {
         return;
      }
      let calling = in_call();
      if IN_CALL.swap(calling, Ordering::Relaxed) != calling {
         crate::settings::refresh();
      }
      if calling {
         std::thread::sleep(CALL_POLL);
         continue;
      }
      // A single clear reading can be a reconnect blip: look again first.
      std::thread::sleep(CALL_POLL);
      if in_call() {
         IN_CALL.store(true, Ordering::Relaxed);
         crate::settings::refresh();
         continue;
      }
      NOW.store(false, Ordering::Relaxed);
      let id = crate::notices::show(restart_notice());
      log::info!("halocord update: no call, restarting in {}s", COUNTDOWN.as_secs());
      let until = Instant::now() + COUNTDOWN;
      let mut next_look = Instant::now() + Duration::from_secs(2);
      let mut call_started = false;
      while Instant::now() < until && !NOW.load(Ordering::Relaxed) {
         if HELD.load(Ordering::Relaxed) {
            if let Some(id) = id {
               crate::notices::dismiss(id);
            }
            log::info!("halocord update: restart held until Discord next starts");
            return;
         }
         if Instant::now() >= next_look {
            if in_call() {
               call_started = true;
               break;
            }
            next_look = Instant::now() + Duration::from_secs(2);
         }
         std::thread::sleep(Duration::from_millis(200));
      }
      if call_started {
         if let Some(id) = id {
            crate::notices::dismiss(id);
         }
         log::info!("halocord update: a call started, waiting again");
         continue;
      }
      log::info!("halocord update: restarting Discord");
      if let Err(err) = crate::recovery::restart() {
         log::warn!("halocord update: restart: {err}");
         set(State::Failed(format!("The update is installed, but Discord did not restart: {err}")));
      }
      return;
   }
}

fn restart_notice() -> crate::notices::Notice {
   let mut notice = crate::notices::Notice::plain(
      "HaloCord",
      "HaloCord updated, restarting",
      Some(&format!(
         "Discord restarts in {} seconds to finish the update.",
         COUNTDOWN.as_secs()
      )),
   );
   notice.duration = Some(COUNTDOWN + Duration::from_secs(5));
   notice.actions = vec![
      crate::notices::NoticeAction::new("Restart now", true, || {
         NOW.store(true, Ordering::Relaxed);
      }),
      crate::notices::NoticeAction::new("Later", false, || {
         HELD.store(true, Ordering::Relaxed);
         crate::settings::refresh();
      }),
   ];
   notice
}

fn show_restart_needed() {
   let mut notice = crate::notices::Notice::plain(
      "HaloCord",
      "HaloCord updated",
      Some("Restart Discord to finish the update."),
   );
   notice.duration = Some(Duration::from_secs(15));
   notice.actions = vec![crate::notices::NoticeAction::new("Restart now", true, restart_now)];
   crate::notices::show(notice);
}

/// Whether Later held the restart for this run.
pub fn held() -> bool {
   HELD.load(Ordering::Relaxed)
}

/// Lets a held restart go ahead again, as the reset does.
pub fn unhold() {
   HELD.store(false, Ordering::Relaxed);
   if matches!(state(), State::Installed(_)) && crate::config::load().auto_restart {
      restart_when_safe();
   }
}

/// For the settings page's reset and switches: a switch turned on picks up
/// what waits for it.
pub fn settings_changed() {
   let config = crate::config::load();
   match state() {
      State::Installed(_) if config.auto_restart && !held() => restart_when_safe(),
      State::Available(_) if config.auto_install => install_available(),
      _ => {},
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn feed(bytes: &[u8], build: &str) -> Feed {
      Feed {
         build:  build.to_owned(),
         url:    "phoenix.dll".to_owned(),
         sha256: phoenix_runtime::hex(&Sha256::digest(bytes)),
         size:   bytes.len() as u64,
      }
   }

   #[test]
   fn compares_builds_by_time() {
      assert!(newer("202612181015-0c6291bf", "202612171200-aaaaaaa"));
      assert!(!newer("202612171200-aaaaaaa", "202612181015-0c6291bf"));
      assert!(!newer("202612181015-0c6291bf", "202612181015-0c6291bf"));
      assert!(newer("202612181015-0c6291bf", "0"));
      assert!(!newer("junk", "0"));
      assert!(!newer("", "202612181015-0c6291bf"));
   }

   #[test]
   fn describes_builds() {
      assert_eq!(describe("202612181015-0c6291bf"), "18 Dec 2026, 10:15 UTC");
      assert_eq!(describe("0"), "0");
      assert_eq!(describe("202613181015-x"), "202613181015-x");
   }

   #[test]
   fn resolves_relative_urls() {
      assert_eq!(
         resolve("https://example.com/a/halocord-update.json", "phoenix.dll"),
         "https://example.com/a/phoenix.dll"
      );
      assert_eq!(
         resolve("D:\\feed\\halocord-update.json", "phoenix.dll"),
         "D:\\feed\\phoenix.dll"
      );
      assert_eq!(
         resolve("https://example.com/a/f.json", "https://cdn.example.com/x.dll"),
         "https://cdn.example.com/x.dll"
      );
   }

   #[test]
   fn verifies_downloads() {
      let good = b"MZ....phoenix-version:2026.12.14.1351-3317fb429-pre.1;..halocord-build:202612181015-abc;..";
      let entry = feed(good, "202612181015-abc");
      assert_eq!(verify(good, &entry), Ok(()));
      assert!(verify(&good[..good.len() - 1], &entry).is_err());
      let mut tampered = good.to_vec();
      tampered[3] = b'!';
      assert!(verify(&tampered, &entry).is_err());
      let other = feed(good, "202612190000-def");
      assert!(verify(good, &other).unwrap_err().contains("not HaloCord build"));
      let elf = b"\x7fELF..halocord-build:202612181015-abc;";
      assert!(verify(elf, &feed(elf, "202612181015-abc")).is_err());
      assert_eq!(
         phoenix_version(good).as_deref(),
         Some("2026.12.14.1351-3317fb429-pre.1")
      );
      assert_eq!(marker_build(good).as_deref(), Some("202612181015-abc"));
      // A real loader holds the keys in other strings first, as a release build does.
      let real = b"phoenix-version:\xc0\x01;..halocord-build:{};..phoenix-version:\x00\x00..phoenix-version:2026.12.18.0259-ad66afbd-pre.1;halocord-build:202612180259-ad66afbd;";
      assert_eq!(phoenix_version(real).as_deref(), Some("2026.12.18.0259-ad66afbd-pre.1"));
      assert_eq!(marker_build(real).as_deref(), Some("202612180259-ad66afbd"));
      assert_eq!(phoenix_version(b"phoenix-version:;"), None);
   }

   #[test]
   fn reads_feeds() {
      let text = br#"{"build":"202612181015-abc","url":"phoenix.dll","sha256":"00000000000000000000000000000000000000000000000000000000000000ff","size":3}"#;
      let parsed = parse_feed(text).unwrap();
      assert_eq!(parsed.build, "202612181015-abc");
      assert!(parse_feed(br#"{"build":"x","url":"a","sha256":"00","size":1}"#).is_err());
      assert!(parse_feed(b"not json").is_err());
   }

   #[test]
   fn waits_for_calls_and_streams() {
      assert!(!busy_voice(r#"{"connected":false}"#));
      assert!(!busy_voice(r#"{"connected":true,"channel_id":null}"#));
      assert!(busy_voice(r#"{"connected":true,"channel_id":"123"}"#));
      assert!(busy_voice(r#"{"connected":false,"channel_id":"123"}"#));
      assert!(busy_voice(r#"{"connected":false,"channel_id":123}"#));
      assert!(!busy_voice(r#"{"connected":false,"channel_id":"0"}"#));
      assert!(busy_voice(r#"{"streaming":true}"#));
      assert!(busy_voice("garbage"));
   }
}
