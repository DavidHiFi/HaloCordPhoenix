//! `HaloCordPhoenix.exe`, the Windows launcher, also `HaloCordPhoenix [phoenix.dll] [--
//! discord args]`.
//!
//! `Discord.exe` resolves its imports from System32 only (`DependentLoadFlags`
//! 0x800), so a DLL planted beside it is never loaded. This starts it
//! suspended and queues `LoadLibraryW(phoenix.dll)` as an APC on its main
//! thread, which runs once the OS loader finishes and before Discord's own
//! code. Quit Discord first: a second instance hands off to the running one
//! and exits.
//!
//! Without a DLL argument it runs from `%LOCALAPPDATA%\HaloCordPhoenix`, where
//! `HaloCordPhoenix-Setup.exe` puts it and `phoenix.dll`, and starts Discord
//! with that loader. Sunbird's site is only asked for a newer loader or
//! launcher when `HALOCORD_UPSTREAM_UPDATES=1` (`halocord_paths`). The first
//! start copies Sunbird's `%LOCALAPPDATA%\Sunbird` and its plugin folder
//! across, keeping the old ones as a backup. Discord's own files stay
//! untouched, so its updates never undo HaloCord Phoenix. `--shortcuts` makes
//! the Start Menu and Desktop shortcuts. `--check-discord` checks compatibility
//! without writing anything. `--uninstall [--quiet]` removes HaloCord's launch
//! routes and leaves app file removal to Setup.
//!
//! `--channel <stable|prerelease>`, or `SUNBIRD_CHANNEL`, saves the update
//! channel in `launcher.conf` before the download, so an install whose
//! prerelease won't start can go back to stable without Sunbird's settings.
//!
//! `--discord <dir>`, or `SUNBIRD_DISCORD`, starts the Discord Phoenix in
//! `dir` (an install folder holding `app`, or the folder holding the
//! executable). Installing saves it in `discord.txt`, which later starts
//! follow. Without one saved, the launcher looks for Phoenix installs under
//! `%LOCALAPPDATA%` and asks which to use when it finds several.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)] mod channel;
#[cfg(windows)] mod discord;
#[cfg(windows)] mod http;
#[cfg(any(windows, test))] mod loaders;
#[cfg(windows)] mod shortcuts;
#[cfg(any(windows, test))] mod version_info;

#[cfg(windows)]
fn main() {
   misstep::install_panic_hook();
   if let Err(err) = windows::run() {
      windows::alert(&windows::describe(&err));
      std::process::exit(1);
   }
}

#[cfg(not(windows))]
fn main() {
   eprintln!("HaloCordPhoenix only runs on Windows");
}

#[cfg(windows)]
mod windows {
   use std::{
      env,
      ffi::{
         OsStr,
         OsString,
         c_void,
      },
      fs,
      io,
      os::windows::ffi::{
         OsStrExt,
         OsStringExt,
      },
      path::{
         Path,
         PathBuf,
      },
      process::Command,
      ptr,
      thread,
      time::Duration,
   };

   use misstep::{
      OptionExt,
      ResultExt,
   };

   type Handle = *mut c_void;

   #[repr(C)]
   struct ProcessInformation {
      process:    Handle,
      thread:     Handle,
      process_id: u32,
      thread_id:  u32,
   }

   const LAUNCHER_ASSET: &str = if cfg!(target_arch = "aarch64") {
      "sunbird-windows-aarch64.exe"
   } else {
      "sunbird-windows-x86_64.exe"
   };
   const SITE: &str = "https://assets.sunbird.tools";
   /// The released launchers. Google Safe Browsing flagged the whole site for
   /// serving them unsigned, so GitHub serves them until they are signed.
   const RELEASES: &str = "https://github.com/sunbird-tools/sunbird/releases/latest/download";
   const LOADER_ASSET: &str = if cfg!(target_arch = "aarch64") {
      "phoenix-windows-aarch64.dll"
   } else {
      "phoenix-windows-x86_64.dll"
   };
   /// This loader's key in `version.json`'s `discord_loaders`.
   const PLATFORM: &str = if cfg!(target_arch = "aarch64") {
      "windows-aarch64"
   } else {
      "windows-x86_64"
   };

   const CREATE_SUSPENDED: u32 = 0x4;
   const MEM_COMMIT_RESERVE: u32 = 0x3000;
   const PAGE_READWRITE: u32 = 0x4;

   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn CreateProcessW(
         application: *const u16,
         command_line: *mut u16,
         process_attributes: *const c_void,
         thread_attributes: *const c_void,
         inherit_handles: i32,
         flags: u32,
         environment: *const c_void,
         directory: *const u16,
         startup: *const c_void,
         info: *mut ProcessInformation,
      ) -> i32;
      fn VirtualAllocEx(
         process: Handle,
         address: *const c_void,
         size: usize,
         kind: u32,
         protect: u32,
      ) -> *mut c_void;
      fn WriteProcessMemory(
         process: Handle,
         address: *mut c_void,
         buffer: *const c_void,
         size: usize,
         written: *mut usize,
      ) -> i32;
      fn GetModuleHandleW(name: *const u16) -> Handle;
      fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
      fn LoadLibraryW(name: *const u16) -> Handle;
      fn QueueUserAPC(function: *mut c_void, thread: Handle, data: usize) -> u32;
      fn ResumeThread(thread: Handle) -> u32;
      fn TerminateProcess(process: Handle, code: u32) -> i32;
      fn CloseHandle(handle: Handle) -> i32;
      fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
      fn Process32FirstW(snapshot: Handle, entry: *mut c_void) -> i32;
      fn Process32NextW(snapshot: Handle, entry: *mut c_void) -> i32;
      fn Module32FirstW(snapshot: Handle, entry: *mut c_void) -> i32;
      fn Module32NextW(snapshot: Handle, entry: *mut c_void) -> i32;
      fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> Handle;
      fn QueryFullProcessImageNameW(
         process: Handle,
         flags: u32,
         name: *mut u16,
         size: *mut u32,
      ) -> i32;
      fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
   }

   #[link(name = "advapi32")]
   unsafe extern "system" {
      fn RegDeleteKeyValueW(key: isize, sub_key: *const u16, value: *const u16) -> i32;
      fn RegGetValueW(
         key: isize,
         sub_key: *const u16,
         value: *const u16,
         flags: u32,
         kind: *mut u32,
         data: *mut c_void,
         len: *mut u32,
      ) -> i32;
      fn RegSetKeyValueW(
         key: isize,
         sub_key: *const u16,
         value: *const u16,
         kind: u32,
         data: *const c_void,
         len: u32,
      ) -> i32;
   }

   #[link(name = "user32")]
   unsafe extern "system" {
      fn MessageBoxW(window: Handle, text: *const u16, caption: *const u16, kind: u32) -> i32;
   }

   /// Where the site serves `version.json` and the loaders. `SUNBIRD_SITE`
   /// points it at a local server for testing; anything else must be https,
   /// since what it serves is loaded into Discord.
   fn site() -> misstep::Result<String> {
      let site = env::var("SUNBIRD_SITE").unwrap_or_else(|_| SITE.to_owned());
      if !site_allowed(&site) {
         misstep::bail!("SUNBIRD_SITE must be https:// or a localhost server, not {site}");
      }
      Ok(site.trim_end_matches('/').to_owned())
   }

   fn site_allowed(site: &str) -> bool {
      site.starts_with("https://")
         || ["http://127.0.0.1", "http://localhost"]
            .iter()
            .any(|local| {
               site
                  .strip_prefix(local)
                  .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
            })
   }

   /// Shows `text` in a message box, since the launcher has no console.
   pub fn alert(text: &str) {
      // SAFETY: both strings are NUL-terminated and outlive the call.
      unsafe {
         MessageBoxW(
            ptr::null_mut(),
            wide(text).as_ptr(),
            wide("HaloCord Phoenix").as_ptr(),
            0x10,
         )
      };
   }

   /// `err` for a person: its outermost context, a sentence saying what
   /// happened and what to do, then the rest as details for a bug report.
   pub fn describe(err: &misstep::Report) -> String {
      let mut contexts = err.contexts().iter().rev();
      let Some(headline) = contexts.next() else {
         return err.to_string();
      };
      let details = contexts
         .map(ToString::to_string)
         .chain(err.chain().map(ToString::to_string))
         .collect::<Vec<_>>()
         .join(": ");
      format!("{headline}\n\nDetails: {details}")
   }

   /// Asks a yes or no question, true for yes.
   fn ask(text: &str) -> bool {
      // `MB_YESNO | MB_ICONQUESTION`, and `IDYES`.
      // SAFETY: both strings are NUL-terminated and outlive the call.
      unsafe {
         MessageBoxW(
            ptr::null_mut(),
            wide(text).as_ptr(),
            wide("HaloCord Phoenix").as_ptr(),
            0x24,
         ) == 6
      }
   }

   const SNAPSHOT_PROCESSES: u32 = 0x2;
   const SNAPSHOT_MODULES: u32 = 0x8 | 0x10;
   /// `TERMINATE | QUERY_LIMITED_INFORMATION | SYNCHRONIZE`.
   const PROCESS_ACCESS: u32 = 0x0010_1001;

   /// The UTF-16 text in `entry` from byte `at`, up to its NUL.
   fn entry_text(entry: &[u8], at: usize) -> OsString {
      let units: Vec<u16> = entry[at..]
         .as_chunks::<2>()
         .0
         .iter()
         .map(|pair| u16::from_le_bytes(*pair))
         .take_while(|&unit| unit != 0)
         .collect();
      OsString::from_wide(&units)
   }

   /// Every running process of `exe`, opened to end it: Discord's main
   /// process and its helpers. In a channel install that includes an older
   /// build still running, which a second start would hand off to.
   fn running(exe: &Path) -> Vec<(Handle, u32)> {
      let name = exe.file_name().unwrap_or_default();
      let want = exe.as_os_str().to_string_lossy().to_lowercase();
      let channel = |exe: &Path| {
         let root = crate::channel::root(exe.parent()?)?;
         Some(root.as_os_str().to_string_lossy().to_lowercase())
      };
      let want_channel = channel(exe);
      // SAFETY: a process snapshot of the whole system.
      let snapshot = unsafe { CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0) };
      if snapshot as isize == -1 {
         return Vec::new();
      }
      // `PROCESSENTRY32W`: its size first, the pid at 8, the file name at 44.
      let mut entry = [0u64; 71];
      entry[0] = 568;
      let mut found = Vec::new();
      // SAFETY: `entry` is a 568-byte `PROCESSENTRY32W` with its size set.
      let mut more = unsafe { Process32FirstW(snapshot, entry.as_mut_ptr().cast()) } != 0;
      while more {
         let bytes: &[u8] = as_bytes(&entry);
         let pid = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
         if entry_text(bytes, 44).eq_ignore_ascii_case(name) {
            // SAFETY: opens by pid, checked for null below.
            let process = unsafe { OpenProcess(PROCESS_ACCESS, 0, pid) };
            if !process.is_null() {
               let mut path = [0u16; 1024];
               let mut len = u32::try_from(path.len()).unwrap_or(1024);
               // SAFETY: `path` holds `len` units.
               let named = unsafe {
                  QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &raw mut len)
               } != 0;
               let path = String::from_utf16_lossy(&path[..len as usize]).to_lowercase();
               let same = path == want
                  || want_channel.is_some() && channel(Path::new(&path)) == want_channel;
               if named && same {
                  found.push((process, pid));
               } else {
                  // SAFETY: opened above, closed once.
                  unsafe { CloseHandle(process) };
               }
            }
         }
         // SAFETY: as above.
         more = unsafe { Process32NextW(snapshot, entry.as_mut_ptr().cast()) } != 0;
      }
      // SAFETY: the snapshot is closed once.
      unsafe { CloseHandle(snapshot) };
      found
   }

   /// Whether process `pid` has a module named `dll` loaded.
   fn has_module(pid: u32, dll: &OsStr) -> bool {
      // SAFETY: a module snapshot of one process.
      let snapshot = unsafe { CreateToolhelp32Snapshot(SNAPSHOT_MODULES, pid) };
      if snapshot as isize == -1 {
         return false;
      }
      // `MODULEENTRY32W`: its size first, the module name at 48.
      let mut entry = [0u64; 135];
      entry[0] = 1080;
      let mut found = false;
      // SAFETY: `entry` is a 1080-byte `MODULEENTRY32W` with its size set.
      let mut more = unsafe { Module32FirstW(snapshot, entry.as_mut_ptr().cast()) } != 0;
      while more && !found {
         found = entry_text(as_bytes(&entry), 48).eq_ignore_ascii_case(dll);
         // SAFETY: as above.
         more = unsafe { Module32NextW(snapshot, entry.as_mut_ptr().cast()) } != 0;
      }
      // SAFETY: the snapshot is closed once.
      unsafe { CloseHandle(snapshot) };
      found
   }

   const fn as_bytes(words: &[u64]) -> &[u8] {
      // SAFETY: any `u64`s are valid bytes, and the length covers them.
      unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), size_of_val(words)) }
   }

   fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
      text.as_ref().encode_wide().chain([0]).collect()
   }

   fn append_quoted(command: &mut Vec<u16>, arg: &OsStr) {
      const QUOTE: u16 = b'"' as u16;
      const SLASH: u16 = b'\\' as u16;
      command.push(QUOTE);
      let mut slashes = 0;
      for unit in arg.encode_wide() {
         if unit == SLASH {
            slashes += 1;
            continue;
         }
         // Windows treats backslashes before a quote as escapes.
         let count = if unit == QUOTE {
            slashes * 2 + 1
         } else {
            slashes
         };
         command.extend(std::iter::repeat_n(SLASH, count));
         command.push(unit);
         slashes = 0;
      }
      command.extend(std::iter::repeat_n(SLASH, slashes * 2));
      command.push(QUOTE);
   }

   fn check(ok: bool) -> io::Result<()> {
      if ok {
         Ok(())
      } else {
         Err(io::Error::last_os_error())
      }
   }

   /// `--wait-pid <pid>`, which an in-app restart passes so this starts
   /// Discord only once the old one is gone.
   fn wait_pid(
      args: &mut std::iter::Peekable<impl Iterator<Item = OsString>>,
   ) -> misstep::Result<Option<u32>> {
      if args.next_if(|arg| arg == "--wait-pid").is_none() {
         return Ok(None);
      }
      let pid = args
         .next()
         .and_then(|pid| pid.to_str()?.parse::<u32>().ok())
         .context("--wait-pid needs a process id")?;
      Ok(Some(pid))
   }

   /// Waits up to `timeout` for process `pid` to exit. One already gone, or
   /// one this can't open, doesn't wait.
   fn wait_for_exit(pid: u32, timeout: Duration) {
      const SYNCHRONIZE: u32 = 0x0010_0000;
      // SAFETY: opens by pid, checked for null below.
      let process = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
      if process.is_null() {
         return;
      }
      let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
      // SAFETY: opened with SYNCHRONIZE above, and closed once.
      unsafe {
         WaitForSingleObject(process, millis);
         CloseHandle(process);
      }
   }

   /// Set for the launcher a self-update starts, so it doesn't update again.
   const SELF_UPDATED: &str = "SUNBIRD_SELF_UPDATED";
   /// Picks the update channel like `--channel`.
   const CHANNEL_VAR: &str = "SUNBIRD_CHANNEL";
   /// Picks the Discord install like `--discord`. Discord inherits it, so
   /// every restart through the launcher starts the same install.
   const DISCORD_VAR: &str = "SUNBIRD_DISCORD";

   /// Where the launcher takes Sunbird from, as `crates/runtime/src/update.rs`
   /// names them in `launcher.conf`.
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   enum Channel {
      #[default]
      Stable,
      Prerelease,
   }

   impl Channel {
      fn parse(name: &str) -> Option<Self> {
         match name.trim() {
            "stable" => Some(Self::Stable),
            "prerelease" => Some(Self::Prerelease),
            _ => None,
         }
      }

      const fn name(self) -> &'static str {
         match self {
            Self::Stable => "stable",
            Self::Prerelease => "prerelease",
         }
      }

      /// Where `site` serves this channel's `version.json` and `plugins/`.
      fn base(self, site: &str) -> String {
         match self {
            Self::Stable => site.to_owned(),
            Self::Prerelease => format!("{site}/prerelease"),
         }
      }

      /// The channel loader `version` was published on: prerelease builds
      /// carry `-pre.<run>` or `-dev.<run>`.
      fn of_version(version: &str) -> Self {
         if version.contains("-pre.") || version.contains("-dev.") {
            Self::Prerelease
         } else {
            Self::Stable
         }
      }

      /// The last `channel=` line of `conf`; a missing or unknown one is
      /// stable.
      fn from_conf(conf: &str) -> Self {
         conf
            .lines()
            .rev()
            .find_map(|line| {
               let (key, value) = line.split_once('=')?;
               (key.trim() == "channel").then_some(value)
            })
            .and_then(Self::parse)
            .unwrap_or_default()
      }
   }

   /// `--channel <name>`, which comes before the other arguments.
   fn channel_arg(
      args: &mut std::iter::Peekable<impl Iterator<Item = OsString>>,
   ) -> misstep::Result<Option<Channel>> {
      if args.next_if(|arg| arg == "--channel").is_none() {
         return Ok(None);
      }
      let name = args
         .next()
         .context("--channel needs stable or prerelease")?;
      named_channel(&name.to_string_lossy()).map(Some)
   }

   /// `--discord <dir>`, which comes after `--channel`.
   fn discord_arg(
      args: &mut std::iter::Peekable<impl Iterator<Item = OsString>>,
   ) -> misstep::Result<Option<PathBuf>> {
      if args.next_if(|arg| arg == "--discord").is_none() {
         return Ok(None);
      }
      let dir = args
         .next()
         .filter(|dir| !dir.is_empty())
         .context("--discord needs the folder Discord Phoenix is installed in")?;
      Ok(Some(PathBuf::from(dir)))
   }

   /// Whether `args` hand the launcher a DLL: a dev run, which installs
   /// nothing, so it starts the saved Discord like the installed launcher.
   fn dev_run(args: &[OsString]) -> bool {
      args
         .iter()
         .take_while(|arg| *arg != "--")
         .any(|arg| is_dll(arg))
   }

   fn is_dll(arg: &OsStr) -> bool {
      Path::new(arg)
         .extension()
         .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
   }

   /// Where the launcher saves the Discord install it starts.
   const DISCORD_FILE: &str = "discord.txt";

   /// The official installer's Discord, when nothing else names one.
   fn default_app(local: &Path) -> PathBuf {
      local.join(r"DiscordPhoenix\app")
   }

   /// The saved Discord install, while it still holds Phoenix.
   fn saved_app(home: &Path) -> Option<PathBuf> {
      let saved = PathBuf::from(fs::read_to_string(home.join(DISCORD_FILE)).ok()?.trim());
      if let Some(app) = crate::discord::app_in(&saved) {
         return Some(app);
      }
      // A saved channel install whose builds can't be listed (Windows lets
      // known files open without list access) stays picked, rather than
      // discovering and launching a different install. Any other saved path
      // without Phoenix falls through to discovery.
      saved.join("Update.exe").is_file().then_some(saved)
   }

   fn preferred_app(local: &Path, home: &Path, asked: Option<PathBuf>) -> Option<PathBuf> {
      asked
         .or_else(|| env::var_os(DISCORD_VAR).filter(|dir| !dir.is_empty()).map(PathBuf::from))
         .map(|dir| crate::discord::app_in(&dir).unwrap_or(dir))
         .or_else(|| saved_app(home))
         .or_else(|| saved_app(&halocord_paths::legacy_home(local)))
   }

   fn check_discord(local: &Path, home: &Path, asked: Option<PathBuf>) -> i32 {
      if let Some(app) = preferred_app(local, home, asked) {
         return match crate::discord::phoenix(&app) {
            Some(exe) if compatible(&exe) => 0,
            Some(_) => 4,
            None => 3,
         };
      }
      let apps = crate::discord::installs(local);
      if apps.iter().any(|app| crate::discord::phoenix(app).is_some_and(|exe| compatible(&exe))) {
         0
      } else if apps.is_empty() {
         3
      } else {
         4
      }
   }

   fn save_app(home: &Path, app: &Path) -> io::Result<()> {
      let saved = crate::discord::saved_path(app);
      fs::create_dir_all(home)
         .and_then(|()| fs::write(home.join(DISCORD_FILE), saved.as_os_str().as_encoded_bytes()))
   }

   /// The requested or saved install, else a compatible install from discovery.
   /// `None` when the user closes the picker.
   fn discord_app(
      local: &Path,
      home: &Path,
      asked: Option<PathBuf>,
   ) -> Option<PathBuf> {
      if let Some(app) = preferred_app(local, home, asked) {
         return Some(app);
      }
      let found = crate::discord::installs(local);
      let compatible: Vec<_> = found.iter().filter(|app| {
         crate::discord::phoenix(app).is_some_and(|exe| compatible(&exe))
      }).cloned().collect();
      match compatible.len() {
         0 => Some(found.into_iter().next().unwrap_or_else(|| default_app(local))),
         1 => compatible.into_iter().next(),
         _ => Some(compatible[pick(&compatible, &default_app(local))?].clone()),
      }
   }

   /// `TASKDIALOG_BUTTON`, which `commctrl.h` packs to 1 byte.
   #[repr(C, packed)]
   struct TaskButton {
      id:   i32,
      text: *const u16,
   }

   /// `TASKDIALOGCONFIG`, packed like its button.
   #[repr(C, packed)]
   struct TaskConfig {
      size:              u32,
      parent:            Handle,
      instance:          Handle,
      flags:             i32,
      common_buttons:    i32,
      title:             *const u16,
      icon:              *const u16,
      instruction:       *const u16,
      content:           *const u16,
      button_count:      u32,
      buttons:           *const TaskButton,
      default_button:    i32,
      radio_count:       u32,
      radios:            *const TaskButton,
      default_radio:     i32,
      verification:      *const u16,
      expanded:          *const u16,
      expanded_control:  *const u16,
      collapsed_control: *const u16,
      footer_icon:       *const u16,
      footer:            *const u16,
      callback:          *const c_void,
      callback_data:     isize,
      width:             u32,
   }

   /// Asks which of several Discord installs to start, by index. `None` when
   /// the user cancels. Without the task dialog it takes `default`, the
   /// official installer's, when found, else the first, and says so.
   fn pick(apps: &[PathBuf], default: &Path) -> Option<usize> {
      let labels: Vec<String> = apps
         .iter()
         .map(|app| {
            let version = crate::discord::phoenix(app)
               .and_then(|exe| crate::discord::version(&exe))
               .unwrap_or_else(|| "of an unknown version".to_owned());
            format!("Discord {version}\n{}", app.display())
         })
         .collect();
      match command_links(&labels) {
         Choice::Picked(index) => Some(index),
         Choice::Declined => None,
         Choice::NoDialog => {
            let index = apps.iter().position(|app| app == default).unwrap_or(0);
            alert(&format!(
               "HaloCord Phoenix found {} Discord Phoenix installs and starts the one in {}.\n\nRun the \
                HaloCord Phoenix installer with --discord <folder> to start another.",
               apps.len(),
               apps[index].display()
            ));
            Some(index)
         },
      }
   }

   /// What the user did with the picker.
   enum Choice {
      Picked(usize),
      Declined,
      NoDialog,
   }

   /// A task dialog with one command link per label and Cancel.
   fn command_links(labels: &[String]) -> Choice {
      type Show = unsafe extern "system" fn(*const TaskConfig, *mut i32, *mut i32, *mut i32) -> i32;
      /// The first button's id; Cancel is 2.
      const FIRST: i32 = 100;
      // SAFETY: a NUL-terminated name.
      let comctl = unsafe { LoadLibraryW(wide("comctl32.dll").as_ptr()) };
      if comctl.is_null() {
         return Choice::NoDialog;
      }
      // SAFETY: a loaded module and a NUL-terminated name.
      let show = unsafe { GetProcAddress(comctl, c"TaskDialogIndirect".as_ptr().cast()) };
      if show.is_null() {
         return Choice::NoDialog;
      }
      // SAFETY: `TaskDialogIndirect`'s signature in `commctrl.h`.
      let show: Show = unsafe { std::mem::transmute(show) };
      let texts: Vec<Vec<u16>> = labels.iter().map(wide).collect();
      let buttons: Vec<TaskButton> = texts
         .iter()
         .zip(FIRST..)
         .map(|(text, id)| TaskButton { id, text: text.as_ptr() })
         .collect();
      let title = wide("HaloCord Phoenix");
      let instruction = wide("Which Discord should HaloCord Phoenix start?");
      let content = wide(
         "HaloCord Phoenix found more than one Discord Phoenix install and starts the one you pick from \
          now on. Run the HaloCord Phoenix installer again to switch.",
      );
      let config = TaskConfig {
         size: size_of::<TaskConfig>().try_into().unwrap_or(u32::MAX),
         parent: ptr::null_mut(),
         instance: ptr::null_mut(),
         // `TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS`.
         flags: 0x18,
         // `TDCBF_CANCEL_BUTTON`.
         common_buttons: 0x8,
         title: title.as_ptr(),
         icon: ptr::null(),
         instruction: instruction.as_ptr(),
         content: content.as_ptr(),
         button_count: buttons.len().try_into().unwrap_or(0),
         buttons: buttons.as_ptr(),
         default_button: FIRST,
         radio_count: 0,
         radios: ptr::null(),
         default_radio: 0,
         verification: ptr::null(),
         expanded: ptr::null(),
         expanded_control: ptr::null(),
         collapsed_control: ptr::null(),
         footer_icon: ptr::null(),
         footer: ptr::null(),
         callback: ptr::null(),
         callback_data: 0,
         width: 0,
      };
      let mut chosen = 0;
      // SAFETY: the config's strings and buttons outlive the call, and the
      // outputs left null are optional.
      let result =
         unsafe { show(&raw const config, &raw mut chosen, ptr::null_mut(), ptr::null_mut()) };
      if result < 0 {
         return Choice::NoDialog;
      }
      usize::try_from(chosen - FIRST)
         .ok()
         .filter(|&index| index < labels.len())
         .map_or(Choice::Declined, Choice::Picked)
   }

   /// Whether a self-update started this launcher, and the channel
   /// `SUNBIRD_CHANNEL` asks for. Both are removed, so Discord and the
   /// launcher an in-app restart starts don't inherit them: that restart
   /// follows a channel switched in Sunbird's settings since.
   fn take_env() -> (bool, Option<String>) {
      let self_updated = env::var_os(SELF_UPDATED).is_some();
      let channel = env::var(CHANNEL_VAR).ok().filter(|name| !name.is_empty());
      // SAFETY: the launcher is single-threaded.
      unsafe {
         env::remove_var(SELF_UPDATED);
         env::remove_var(CHANNEL_VAR);
      }
      (self_updated, channel)
   }

   /// The channel `--channel`, or else `var`, asks for, if any.
   fn asked_channel(
      args: &mut std::iter::Peekable<impl Iterator<Item = OsString>>,
      var: Option<&str>,
   ) -> misstep::Result<Option<Channel>> {
      if let Some(channel) = channel_arg(args)? {
         return Ok(Some(channel));
      }
      var.map(named_channel).transpose()
   }

   fn named_channel(name: &str) -> misstep::Result<Channel> {
      Channel::parse(name).with_context(|| {
         format!("There is no HaloCord Phoenix channel named {name:?}. Use stable or prerelease.")
      })
   }

   /// `launcher.conf` in Sunbird's home beside `app`'s data, which its
   /// settings write (`crates/runtime-desktop/src/config.rs`).
   fn conf_path(local: &Path, app: &Path) -> PathBuf {
      halocord_paths::data_dir(&crate::discord::data_dir(local, app)).join("launcher.conf")
   }

   /// The channel to update from: the one asked for, saved first so
   /// Sunbird's settings and later starts follow it, or the saved one.
   fn channel(local: &Path, app: &Path, asked: Option<Channel>) -> misstep::Result<Channel> {
      let path = conf_path(local, app);
      let conf = match fs::read_to_string(&path) {
         Ok(conf) => conf,
         Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
         // Saving would drop the file's other settings unseen.
         Err(err) if asked.is_some() => {
            misstep::bail!("HaloCord Phoenix couldn't read {}: {err}", path.display());
         },
         Err(_) => return Ok(Channel::default()),
      };
      let Some(asked) = asked else {
         return Ok(Channel::from_conf(&conf));
      };
      // Without a line it is stable, so going back needs no file.
      if Channel::from_conf(&conf) != asked {
         let fresh = path.with_extension("conf.launcher");
         fs::create_dir_all(path.parent().unwrap_or(local))
            .and_then(|()| fs::write(&fresh, with_channel(&conf, asked)))
            .and_then(|()| fs::rename(&fresh, &path))
            .with_context(|| format!("HaloCord Phoenix couldn't save its channel in {}.", path.display()))?;
      }
      Ok(asked)
   }

   /// `conf` with its `channel=` lines replaced by one for `channel`.
   fn with_channel(conf: &str, channel: Channel) -> String {
      let mut text = String::new();
      for line in conf.lines() {
         if line
            .split_once('=')
            .is_none_or(|(key, _)| key.trim() != "channel")
         {
            text.push_str(line);
            text.push('\n');
         }
      }
      text.push_str("channel=");
      text.push_str(channel.name());
      text.push('\n');
      text
   }

   pub fn run() -> misstep::Result<()> {
      let local = env::var_os("LOCALAPPDATA")
         .filter(|dir| !dir.is_empty())
         .map(PathBuf::from)
         .context("Windows didn't say where your AppData folder is (LOCALAPPDATA is unset).")?;
      let home = halocord_paths::home(&local);
      let (self_updated, channel_var) = take_env();
      let mut args = env::args_os().skip(1).peekable();
      if let Some(pid) = wait_pid(&mut args)? {
         wait_for_exit(pid, Duration::from_secs(15));
      }
      let asked = asked_channel(&mut args, channel_var.as_deref())?;
      let asked_app = discord_arg(&mut args)?;
      if args.next_if(|arg| arg == "--check-discord").is_some() {
         std::process::exit(check_discord(&local, &home, asked_app));
      }
      if args.next_if(|arg| arg == "--uninstall").is_some() {
         let quiet = args.peek().is_some_and(|arg| arg == "--quiet");
         let result = uninstall(&local, &home, asked_app.as_deref(), quiet);
         if quiet && result.is_err() {
            std::process::exit(2);
         }
         return result;
      }
      if args.next_if(|arg| arg == "--shortcuts").is_some() {
         if let Some(dir) = asked_app {
            let Some(app) = crate::discord::app_in(&dir) else { std::process::exit(3) };
            if !crate::discord::phoenix(&app).is_some_and(|exe| compatible(&exe)) {
               std::process::exit(4);
            }
            if save_app(&home, &app).is_err() {
               std::process::exit(2);
            }
         }
         let launcher = home.join(halocord_paths::LAUNCHER);
         // HaloCordPhoenix-Setup.exe runs this windowless and reports a
         // failure itself, so it gets an exit code rather than a dialog.
         if crate::shortcuts::sync(&launcher, &halocord_paths::legacy_launcher(&local), false).is_err() {
            std::process::exit(2);
         }
         return Ok(());
      }
      let args: Vec<OsString> = args.collect();
      let dev = dev_run(&args);
      let installing = !dev
         && !same_file(&env::current_exe()?, &home.join(halocord_paths::LAUNCHER));
      let save_selection = !dev && (asked_app.is_some() || env::var_os(DISCORD_VAR).is_none());
      let mut args = args.into_iter().peekable();
      let secondary = halocord_paths::second_client::is_secondary();
      // Keep profile maintenance and restarts from rewriting the same
      // files while the previous process is handing off to its replacement.
      let _profile_write = if secondary {
         match halocord_paths::second_client::lock_for_launch() {
            Ok(guard) => Some(guard),
            Err(reason) => misstep::bail!("{reason}"),
         }
      } else {
         None
      };
      // A private launch must use the exact directory just prepared. Normal
      // channel discovery also considers nested, older rollback copies.
      let app = if secondary {
         local.join("DiscordPhoenix").join("client")
      } else {
         let Some(app) = discord_app(&local, &home, asked_app) else {
            return Ok(());
         };
         app
      };
      let mut no_runtime = false;
      while args
         .next_if(|arg| arg == "--no-runtime" || arg == "--gate-only")
         .is_some()
      {
         no_runtime = true;
      }
      let exe = phoenix_exe(&app)?;
      let _ = halocord_paths::move_home(&local);
      if installing || save_selection {
         let _ = save_app(&home, &app);
      }
      // SAFETY: the launcher is single-threaded. Restarts resolve the channel's current build.
      unsafe { env::set_var(DISCORD_VAR, crate::discord::saved_path(&app)) };
      let explicit = args.next_if(|arg| is_dll(arg));
      // A restart (including safe mode) must keep this private installation.
      let explicit = if secondary {
         Some(home.join("phoenix.dll").into_os_string())
      } else {
         explicit
      };
      while args
         .next_if(|arg| arg == "--no-runtime" || arg == "--gate-only")
         .is_some()
      {
         no_runtime = true;
      }
      let launcher = if explicit.is_some() {
         env::current_exe()?
      } else {
         home.join(halocord_paths::LAUNCHER)
      };
      let dll = if let Some(path) = &explicit {
         PathBuf::from(path)
      } else if let Some(dll) = install(&local, &home, &app, self_updated, asked)? {
         dll
      } else {
         return Ok(());
      };
      let dll = dll
         .canonicalize()
         .context("HaloCord Phoenix couldn't find its phoenix.dll. Run HaloCordPhoenix-Setup.exe again.")?;
      args.next_if(|arg| arg == "--");
      let args: Vec<OsString> = if secondary {
         halocord_paths::second_client::FLAGS.map(OsString::from).into()
      } else {
         args.collect()
      };

      // A second Discord hands off to the running one and exits, so Sunbird
      // would never run in the Discord the user sees.
      let open = running(&exe);
      if secondary && !open.is_empty() {
         for (process, _) in open {
            // SAFETY: running returned owned handles. Never close a running client.
            unsafe { CloseHandle(process) };
         }
         return Ok(());
      }
      if !open.is_empty() {
         let dll_name = dll.file_name().unwrap_or_default();
         let with_sunbird = open.iter().any(|&(_, pid)| has_module(pid, dll_name));
         let restart = if no_runtime {
            ask(
               "Discord is already running.\n\nRestart it without the HaloCord Phoenix plugin runtime? A \
                call you are in will end.",
            )
         } else {
            !with_sunbird
               && ask(
                  "Discord is already running without HaloCord Phoenix.\n\nRestart it with HaloCord Phoenix? A call \
                   you are in will end.",
               )
         };
         for &(process, _) in &open {
            if restart {
               // SAFETY: opened with TERMINATE by `running`.
               unsafe { TerminateProcess(process, 0) };
            }
         }
         for (process, _) in open {
            if restart {
               // SAFETY: opened with SYNCHRONIZE by `running`.
               unsafe { WaitForSingleObject(process, 5000) };
            }
            // SAFETY: opened by `running`, closed once.
            unsafe { CloseHandle(process) };
         }
         if !restart {
            // Brings the running Discord forward, or leaves it as the user chose.
            if with_sunbird {
               Command::new(&exe).args(&args).current_dir(&app).spawn()?;
            }
            return Ok(());
         }
      }

      // No Discord runs now, so the plugin data moves across before one starts.
      // A private launcher already completed migration while acquiring its
      // profile guard. The main client can fall back to the old settings home.
      if !secondary {
         let _ = halocord_paths::move_data(&crate::discord::data_dir(&local, &app));
      }
      if !secondary && let Err(err) = crate::discord::apply(&home, &app, PLATFORM) {
         alert(&format!("{err:#}"));
      }
      // An update may have renamed the executable.
      let exe = phoenix_exe(&app)?;
      set_restart_env(&launcher, explicit.as_ref().map(|_| dll.as_path()), no_runtime);
      launch(&exe, &app, &dll, &args).context(
         "HaloCord Phoenix couldn't start Discord. If an antivirus blocked it, allow HaloCord Phoenix and open it \
          again.",
      )
   }

   /// Phoenix's executable in `app`, or why there is none.
   fn phoenix_exe(app: &Path) -> misstep::Result<PathBuf> {
      if let Some(exe) = crate::discord::phoenix(app) {
         if compatible(&exe) {
            return Ok(exe);
         }
         let found = crate::discord::version(&exe).unwrap_or_else(|| "unknown".to_owned());
         misstep::bail!(
            "HaloCord can't open this version of Discord ({found}). Open HaloCord Setup to get a supported version, or open Discord from its own Start menu shortcut."
         );
      }
      if crate::discord::client(app).is_some() {
         misstep::bail!(
            "{} holds ordinary Discord. Open it from the Windows Start menu, or use HaloCord Setup to get a supported version.",
            app.display()
         );
      }
      misstep::bail!(
         "Supported Discord was not found in {}. Open HaloCord Setup to get a supported version.",
         app.display()
      );
   }

   fn compatible(exe: &Path) -> bool {
      crate::discord::compatible(exe, PLATFORM)
   }

   fn set_restart_env(launcher: &Path, explicit_dll: Option<&Path>, no_runtime: bool) {
      let mut restart_args = Vec::new();
      if no_runtime {
         restart_args.extend("--no-runtime ".encode_utf16());
      }
      if let Some(dll) = explicit_dll {
         append_quoted(&mut restart_args, dll.as_os_str());
         restart_args.push(u16::from(b' '));
      }
      restart_args.extend("--".encode_utf16());
      // SAFETY: the launcher is single-threaded. Discord and its restart helper
      // inherit these settings with the rest of the environment.
      unsafe {
         env::set_var("SUNBIRD_RESTART_EXE", launcher);
         env::set_var("SUNBIRD_RESTART_ARGS", OsString::from_wide(&restart_args));
         if no_runtime {
            env::set_var("SUNBIRD_GATE_ONLY", "1");
         }
      }
   }

   fn launch(
      exe: &Path,
      app: &Path,
      dll: &Path,
      args: &[OsString],
   ) -> misstep::Result<()> {
      let mut command = Vec::new();
      append_quoted(&mut command, exe.as_os_str());
      for arg in args {
         command.push(u16::from(b' '));
         append_quoted(&mut command, arg);
      }
      command.push(0);

      // STARTUPINFOW is 104 bytes on x64 and only `cb` must be set.
      let mut startup = [0u64; 13];
      startup[0] = 104;
      let mut info = ProcessInformation {
         process:    ptr::null_mut(),
         thread:     ptr::null_mut(),
         process_id: 0,
         thread_id:  0,
      };
      // SAFETY: every pointer is valid for the call and the strings are
      // NUL-terminated.
      check(unsafe {
         CreateProcessW(
            wide(exe).as_ptr(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_SUSPENDED,
            ptr::null(),
            wide(app).as_ptr(),
            startup.as_ptr().cast(),
            &raw mut info,
         ) != 0
      })?;

      let queued = queue_load(&info, &wide(dll));
      if queued.is_err() {
         // SAFETY: `info.process` is the suspended child created above.
         unsafe { TerminateProcess(info.process, 1) };
      } else {
         // SAFETY: `info.thread` is the child's suspended main thread.
         unsafe { ResumeThread(info.thread) };
      }
      // SAFETY: both handles came from CreateProcessW and are closed once.
      unsafe {
         CloseHandle(info.thread);
         CloseHandle(info.process);
      }
      queued?;
      println!(
         "started Discord (pid {}) with {}",
         info.process_id,
         dll.display()
      );
      Ok(())
   }

   /// Copies `dll` into the child and queues `LoadLibraryW` on its main
   /// thread. kernel32 sits at the same address in every process of a boot.
   fn queue_load(info: &ProcessInformation, dll: &[u16]) -> io::Result<()> {
      let size = size_of_val(dll);
      // SAFETY: `info.process` is a live process handle with full access.
      let remote = unsafe {
         VirtualAllocEx(
            info.process,
            ptr::null(),
            size,
            MEM_COMMIT_RESERVE,
            PAGE_READWRITE,
         )
      };
      check(!remote.is_null())?;
      // SAFETY: `remote` holds `size` bytes and `dll` is `size` bytes long.
      check(unsafe {
         WriteProcessMemory(
            info.process,
            remote,
            dll.as_ptr().cast(),
            size,
            ptr::null_mut(),
         ) != 0
      })?;
      // SAFETY: kernel32 is always loaded and the names are NUL-terminated.
      let load = unsafe {
         GetProcAddress(
            GetModuleHandleW(wide("kernel32.dll").as_ptr()),
            c"LoadLibraryW".as_ptr().cast(),
         )
      };
      check(!load.is_null())?;
      // SAFETY: LoadLibraryW takes one pointer argument, as an APC does.
      check(unsafe { QueueUserAPC(load, info.thread, remote as usize) } != 0)
   }

   /// Copies this launcher into `home`, adds its shortcuts once, and brings
   /// the launcher and `phoenix.dll` up to the site's versions. A failed
   /// update keeps what is already there, so Sunbird still starts offline.
   /// `None` when a newer launcher took over the start. A loader from another
   /// channel than the one `asked` or saved is replaced even with updates off,
   /// and a Discord build in `app` the newest loader no longer runs on gets
   /// the one the site keeps for it. One older than the channel's pin keeps
   /// a loader that downloads that pin until it is staged.
   fn install(
      local: &Path,
      home: &Path,
      app: &Path,
      self_updated: bool,
      asked: Option<Channel>,
   ) -> misstep::Result<Option<PathBuf>> {
      let channel = channel(local, app, asked)?;
      fs::create_dir_all(home)?;
      let launcher = home.join(halocord_paths::LAUNCHER);
      // What the last self-update moved aside, once that launcher exited.
      let _ = fs::remove_file(home.join(format!("{}.old", halocord_paths::LAUNCHER)));
      let me = env::current_exe()?;
      let copied = !same_file(&me, &launcher);
      if copied {
         fs::copy(&me, &launcher).with_context(|| {
            format!("HaloCord Phoenix couldn't install itself into {}.", home.display())
         })?;
         // Missing shortcuts never stop Discord from starting, and a shortcut
         // the user deleted stays deleted until they run the installer again.
         let _ = crate::shortcuts::sync(&launcher, &halocord_paths::legacy_launcher(local), false);
      }
      let dll = home.join("phoenix.dll");
      // HaloCordPhoenix-Setup.exe installs the loader. Sunbird's site would
      // replace it with upstream's, so it is only asked when opted in.
      if !halocord_paths::upstream_updates() {
         if dll.is_file() {
            return Ok(Some(dll));
         }
         misstep::bail!(
            "HaloCord Phoenix's loader is missing from {}.\n\nRun HaloCordPhoenix-Setup.exe \
             again to put it back.",
            home.display()
         );
      }
      let auto = auto_update(local, app);
      let installed = fs::read_to_string(home.join("version.txt")).unwrap_or_default();
      let switching = Channel::of_version(installed.trim()) != channel;
      // A missing DLL is always downloaded, whatever the setting says.
      if dll.is_file() && !auto && !switching {
         return Ok(Some(dll));
      }
      let updated = site().and_then(|root| {
         let site = channel.base(&root);
         let manifest =
            crate::http::text(&format!("{site}/version.json"), Duration::from_secs(10))?;
         // A failed self-update never stops Discord from starting with this
         // launcher.
         if auto
            && !self_updated
            && let Some(expected) = listed_crc(&manifest, LAUNCHER_ASSET)
            && self_update(&site, &launcher, expected).unwrap_or(false)
         {
            return Ok(false);
         }
         let build = crate::discord::effective(home, app);
         let mapped = build
            .as_deref()
            .and_then(|build| crate::loaders::mapped(&manifest, build, PLATFORM));
         let source = if let Some(old) = mapped {
            // Both channels' site keeps it at its root.
            Source {
               url:     format!("{root}/loaders/{}/{LOADER_ASSET}", old.release),
               version: old.version,
               crc:     old.crc,
            }
         } else {
            let version = loader_version(&manifest).context("version.json has no loader")?;
            if !switching
               && installed.trim() != version
               && fetches_discord(&dll)
               && let Some(pin) = waiting_for(&site, build.as_deref())
            {
               println!("keeping {} until Discord {pin} is staged", installed.trim());
               return Ok(true);
            }
            Source {
               url: format!("{site}/plugins/{LOADER_ASSET}"),
               version,
               crc: listed_crc(&manifest, LOADER_ASSET)
                  .context("version.json lists no CRC-32 for the loader")?,
            }
         };
         update(&source, home, &dll).map(|()| true)
      });
      match updated {
         Ok(false) => Ok(None),
         Err(err) if !dll.is_file() => {
            Err(err.context(
               "HaloCord Phoenix couldn't download its files, so Discord wasn't started.\n\nCheck your \
                internet connection, then open HaloCord Phoenix again. A Wi-Fi sign-in page or an \
                antivirus can also block the download.",
            ))
         },
         _ => Ok(Some(dll)),
      }
   }

   /// The Discord build `site`'s newest loader is released with, when
   /// `build`, the one this start runs, is older. Sunbird downloads that build
   /// in the background (`runtime-desktop/src/discord_update.rs`), and the
   /// start that installs it brings the loader too, so a new loader never runs
   /// on the Discord its release replaced. `None` offline or without a pin,
   /// which takes the newest loader as before.
   fn waiting_for(site: &str, build: Option<&str>) -> Option<String> {
      let build = build?;
      let pins = crate::http::text(&format!("{site}/discord.json"), Duration::from_secs(10)).ok()?;
      let pin = crate::loaders::pinned(&pins, PLATFORM)?;
      crate::loaders::older(build, pin).then(|| pin.to_owned())
   }

   /// Whether `dll` is a loader that downloads the pinned Discord by itself
   /// (`runtime-desktop/src/discord_update.rs`), and so may be kept until it
   /// has. An older one asks only once, so keeping it after that answer would
   /// never update Sunbird again.
   fn fetches_discord(dll: &Path) -> bool {
      const MARK: &[u8] = b"sunbird-fetches-discord;";
      fs::read(dll).is_ok_and(|bytes| bytes.windows(MARK.len()).any(|window| window == MARK))
   }

   /// Replaces `launcher` with the site's when its CRC-32 is not `expected`,
   /// and starts the new one with this one's arguments. True once it runs.
   fn self_update(site: &str, launcher: &Path, expected: u32) -> misstep::Result<bool> {
      if crc32fast::hash(&fs::read(launcher)?) == expected {
         return Ok(false);
      }
      let fresh = launcher.with_file_name(format!(
         "{}.{}.new",
         halocord_paths::LAUNCHER,
         std::process::id()
      ));
      // A local test site serves its own launcher.
      let url = if site == SITE {
         format!("{RELEASES}/{LAUNCHER_ASSET}")
      } else {
         format!("{site}/plugins/{LAUNCHER_ASSET}")
      };
      let installed = crate::http::download(&url, &fresh, Duration::from_secs(60)).and_then(|()| {
         if !is_launcher(&fs::read(&fresh)?, expected) {
            misstep::bail!("the downloaded launcher is not the one version.json lists");
         }
         Ok(replace(launcher, &fresh)?)
      });
      if installed.is_err() {
         let _ = fs::remove_file(&fresh);
      }
      installed?;
      Command::new(launcher)
         .args(env::args_os().skip(1))
         .env(SELF_UPDATED, "1")
         .spawn()?;
      Ok(true)
   }

   /// Whether `bytes` are a PE image with CRC-32 `expected`.
   fn is_launcher(bytes: &[u8], expected: u32) -> bool {
      bytes.starts_with(b"MZ") && crc32fast::hash(bytes) == expected
   }

   /// The CRC-32 `version.json` lists for `file`, in `launcher_crcs` or
   /// `loader_crcs`.
   fn listed_crc(manifest: &str, file: &str) -> Option<u32> {
      let key = format!("\"{file}\"");
      let rest = manifest[manifest.find(&key)? + key.len()..]
         .trim_start()
         .strip_prefix(':')?
         .trim_start();
      let end = rest
         .find(|c: char| !c.is_ascii_digit())
         .unwrap_or(rest.len());
      rest[..end].parse().ok()
   }

   /// Puts `fresh` in place of `dest`. Windows lets a running launcher or a
   /// mapped DLL be renamed but not overwritten, so `dest` moves aside to
   /// `.old`, and back when `fresh` can't take its place.
   fn replace(dest: &Path, fresh: &Path) -> io::Result<()> {
      let mut old = dest.as_os_str().to_owned();
      old.push(".old");
      let old = PathBuf::from(old);
      let _ = fs::remove_file(&old);
      let moved = dest.is_file();
      if moved {
         fs::rename(dest, &old)?;
      }
      if let Err(err) = fs::rename(fresh, dest) {
         if moved {
            let _ = fs::rename(&old, dest);
         }
         return Err(err);
      }
      // Fails while the old copy still runs; the next start removes it.
      let _ = fs::remove_file(&old);
      Ok(())
   }

   /// Whether `launcher.conf`, which Sunbird's settings write into its home
   /// (`crates/runtime-desktop/src/config.rs`), leaves updates on.
   fn auto_update(local: &Path, app: &Path) -> bool {
      fs::read_to_string(conf_path(local, app)).map_or(true, |text| auto_update_in(&text))
   }

   fn auto_update_in(conf: &str) -> bool {
      !conf.lines().any(|line| {
         line
            .split_once('=')
            .is_some_and(|(key, value)| key.trim() == "auto_update" && value.trim() == "false")
      })
   }

   fn same_file(a: &Path, b: &Path) -> bool {
      a.canonicalize()
         .ok()
         .zip(b.canonicalize().ok())
         .is_some_and(|(a, b)| a == b)
   }

   /// The loader this start wants: the site's newest, or the one it keeps for
   /// a Discord build the newest no longer runs on.
   struct Source<'a> {
      url:     String,
      version: &'a str,
      crc:     u32,
   }

   /// Downloads `phoenix.dll` when the wanted loader's version differs from
   /// the one recorded beside it. A running Discord keeps the old DLL mapped,
   /// which Windows lets us rename but not overwrite.
   fn update(source: &Source<'_>, home: &Path, dll: &Path) -> misstep::Result<()> {
      let version = source.version;
      let stamp = home.join("version.txt");
      if dll.is_file() && fs::read_to_string(&stamp).is_ok_and(|have| have.trim() == version) {
         return Ok(());
      }
      let expected = source.crc;
      // Per process, so a second launch mid-download writes its own file.
      let fresh = home.join(format!("phoenix.dll.{}.new", std::process::id()));
      // Discord waits on this download. With a DLL to fall back on, a slow one
      // gives up sooner; a first install has nothing else, so it keeps trying.
      let attempts = if dll.is_file() { 1 } else { 3 };
      let url = &source.url;
      let mut downloaded = crate::http::download(url, &fresh, Duration::from_secs(60));
      for _ in 1..attempts {
         if downloaded.is_ok() {
            break;
         }
         thread::sleep(Duration::from_secs(2));
         downloaded = crate::http::download(url, &fresh, Duration::from_secs(60));
      }
      if let Err(err) = downloaded {
         let _ = fs::remove_file(&fresh);
         return Err(err);
      }
      // A captive portal, a wrong deploy or a cut-off transfer still writes
      // its body here, and Discord then can't load it and shows the access
      // gate with no error.
      if !fs::read(&fresh).is_ok_and(|bytes| is_loader(&bytes, expected)) {
         let _ = fs::remove_file(&fresh);
         misstep::bail!("the downloaded phoenix.dll doesn't match the one version.json lists");
      }
      if let Err(install) = replace(dll, &fresh) {
         // A failed swap must not leave Sunbird without a DLL: the one moved
         // aside went back into place, and this launch carries on with it.
         let _ = fs::remove_file(&fresh);
         if dll.is_file() {
            return Ok(());
         }
         misstep::bail!("installing phoenix.dll failed: {install}");
      }
      fs::write(stamp, version)?;
      Ok(())
   }

   /// Whether `bytes` are a PE image with CRC-32 `expected`, carrying the
   /// version marker every loader is built with (`crates/runtime/src/update.rs`).
   fn is_loader(bytes: &[u8], expected: u32) -> bool {
      is_launcher(bytes, expected)
         && bytes
            .windows(16)
            .any(|window| window == b"phoenix-version:")
   }

   /// `"loader": "<version>"` from `version.json`.
   fn loader_version(manifest: &str) -> Option<&str> {
      let rest = &manifest[manifest.find("\"loader\"")? + 8..];
      let rest = &rest[rest.find('"')? + 1..];
      rest.get(..rest.find('"')?)
   }

   /// Repairs old launch routes before Setup removes the application's files.
   fn uninstall(local: &Path, home: &Path, asked: Option<&Path>, quiet: bool) -> misstep::Result<()> {
      let app = asked
         .and_then(crate::discord::app_in)
         .or_else(|| saved_app(home))
         .unwrap_or_else(|| default_app(local));
      let launcher = halocord_paths::launcher(local);
      let legacy = halocord_paths::legacy_launcher(local);
      let launchers = [launcher.as_path(), legacy.as_path()];
      let native = crate::discord::phoenix(&app);
      let stock = crate::discord::stock(local, "Discord");
      let fallback = stock.as_deref().or(native.as_deref());
      crate::shortcuts::sync(&launcher, &legacy, true)?;
      crate::shortcuts::restore(&launchers, fallback)?;
      for name in [RUN_VALUE, LEGACY_RUN_VALUE] {
         if read_value(RUN_KEY, name).is_some_and(|command| launchers.iter().any(|path| names(&command, path))) {
            remove_value(RUN_KEY, name)?;
         }
      }
      for name in ["Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment", "DiscordPhoenix"] {
         if let Some(command) = read_value(RUN_KEY, name)
            && launchers.iter().any(|path| names(&command, path))
         {
            let stock = crate::discord::stock(local, name);
            let named = native.as_deref().filter(|exe| {
               exe.file_stem().is_some_and(|stem| stem.eq_ignore_ascii_case(name))
            });
            let target = if name == "Discord" { fallback } else { stock.as_deref().or(named) };
            if let Some(target) = target {
               let (_, args) = command_exe(&command).unwrap_or_default();
               write_value(RUN_KEY, name, &format!("\"{}\"{args}", target.display()))?;
            } else {
               remove_value(RUN_KEY, name)?;
            }
         }
      }
      if read_value(LINK_KEY, "").is_some_and(|command| launchers.iter().any(|path| names(&command, path))) {
         if let Some(exe) = fallback {
            write_value(LINK_KEY, "", &format!("\"{}\" --url \"%1\"", exe.display()))?;
         } else {
            remove_value(LINK_KEY, "")?;
         }
      }
      if !quiet {
         Command::new(home.join("HaloCordPhoenix-Setup.exe"))
            .arg("--uninstall")
            .spawn()
            .context("Open HaloCord Setup to finish removing HaloCord.")?;
      }
      Ok(())
   }

   /// `HKEY_CURRENT_USER`, a sign-extended predefined handle.
   const HKEY_CURRENT_USER: isize = 0x8000_0001_u32.cast_signed() as isize;
   const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
   /// The start-at-login value `crates/ui-desktop/src/windows.rs` writes.
   const RUN_VALUE: &str = "HaloCordPhoenix";
   const LEGACY_RUN_VALUE: &str = "Sunbird";
   const LINK_KEY: &str = r"Software\Classes\discord\shell\open\command";
   const REG_SZ: u32 = 1;
   const RRF_RT_REG_SZ: u32 = 0x0002;

   /// A `REG_SZ` under `HKEY_CURRENT_USER`, when there is one.
   fn read_value(key: &str, name: &str) -> Option<String> {
      let mut data = vec![0u16; 2048];
      let mut len = u32::try_from(data.len() * 2).ok()?;
      // SAFETY: `data` holds `len` bytes, and both strings are NUL-terminated.
      let status = unsafe {
         RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &raw mut len,
         )
      };
      if status != 0 {
         return None;
      }
      let units = &data[..(len as usize / 2).min(data.len())];
      let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
      Some(String::from_utf16_lossy(&units[..end]))
   }

   fn write_value(key: &str, name: &str, value: &str) -> misstep::Result<()> {
      let data = wide(value);
      let len = u32::try_from(data.len() * 2)?;
      // SAFETY: `data` holds `len` bytes, and both strings are NUL-terminated.
      let status = unsafe {
         RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            len,
         )
      };
      if status != 0 {
         misstep::bail!("Windows could not restore Discord's launch route ({status}).");
      }
      Ok(())
   }

   fn remove_value(key: &str, name: &str) -> misstep::Result<()> {
      // SAFETY: both strings are NUL-terminated and outlive the call.
      let status = unsafe {
         RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr())
      };
      if status != 0 && status != 2 {
         misstep::bail!("Windows could not remove HaloCord's launch route ({status}).");
      }
      Ok(())
   }

   fn command_exe(command: &str) -> Option<(&str, &str)> {
      let command = command.trim_start();
      if let Some(quoted) = command.strip_prefix('"') {
         let (exe, args) = quoted.split_once('"')?;
         (args.is_empty() || args.starts_with(char::is_whitespace)).then_some((exe, args))
      } else {
         Some(command.split_at(command.find(char::is_whitespace).unwrap_or(command.len())))
      }
   }

   /// Match the executable at the start, never a path mentioned in an argument.
   fn names(command: &str, launcher: &Path) -> bool {
      command_exe(command).is_some_and(|(exe, _)| crate::discord::same_path(Path::new(exe), launcher))
   }

   #[cfg(test)]
   mod tests {
      #[test]
      fn registry_repair_only_matches_the_launcher_as_the_program() {
         use std::path::Path;

         let launcher = Path::new(r"C:\Some Folder\HaloCordPhoenix.exe");
         assert!(super::names(r#""c:\some folder\halocordphoenix.exe" -- --url "%1""#, launcher));
         assert!(!super::names(r#""C:\Discord\Update.exe" "C:\Some Folder\HaloCordPhoenix.exe""#, launcher));
         assert!(!super::names(r#""C:\Some Folder\HaloCordPhoenix.exe.old""#, launcher));
      }

      #[test]
      fn quotes_windows_arguments_for_restart() {
         for (arg, quoted) in [
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"a\"b"#, r#""a\\\"b""#),
         ] {
            let mut command = Vec::new();
            super::append_quoted(&mut command, arg.as_ref());
            assert_eq!(String::from_utf16(&command).unwrap(), quoted);
         }
      }

      #[test]
      fn reads_the_loader_version() {
         let manifest = "{\n  \"loader\": \"2026.11.23.2353-b51d77c\",\n  \"plugins\": {}\n}";
         assert_eq!(
            super::loader_version(manifest),
            Some("2026.11.23.2353-b51d77c")
         );
         assert_eq!(super::loader_version("{}"), None);
      }

      #[test]
      fn reads_listed_crcs() {
         const EXE: &str = "sunbird-windows-x86_64.exe";
         const DLL: &str = "phoenix-windows-x86_64.dll";
         let manifest = "{\n  \"loader\": \"1\",\n  \"loader_crcs\": {\n    \
                         \"phoenix-windows-x86_64.dll\": 169525743\n  },\n  \
                         \"launcher_crcs\": {\n    \"sunbird-linux.sh\": 7,\n    \
                         \"sunbird-windows-x86_64.exe\": 3735928559\n  },\n  \"plugins\": {}\n}";
         assert_eq!(super::listed_crc(manifest, EXE), Some(0xDEAD_BEEF));
         assert_eq!(super::listed_crc(manifest, DLL), Some(169_525_743));
         assert_eq!(super::listed_crc("{\"loader\": \"1\"}", DLL), None);
         assert_eq!(super::listed_crc("{\"sunbird-windows-x86_64.exe\": \"x\"}", EXE), None);
      }

      #[test]
      fn describes_errors_for_people() {
         use misstep::ResultExt as _;

         fn download() -> misstep::Result<()> {
            Err(std::io::Error::other("HTTP 404")).context("fetching version.json")?;
            Ok(())
         }
         let err = download().context("HaloCord Phoenix couldn't download its files.").unwrap_err();
         assert_eq!(
            super::describe(&err),
            "HaloCord Phoenix couldn't download its files.\n\nDetails: fetching version.json: HTTP 404"
         );
         let bare: misstep::Report = std::io::Error::other("no context").into();
         assert_eq!(super::describe(&bare), "no context");
      }

      #[test]
      fn checks_a_downloaded_launcher() {
         // The standard CRC-32 check value.
         assert_eq!(crc32fast::hash(b"123456789"), 0xCBF4_3926);
         let exe = b"MZ\x90\0rest";
         let crc = crc32fast::hash(exe);
         assert!(super::is_launcher(exe, crc));
         assert!(!super::is_launcher(exe, crc ^ 1));
         assert!(!super::is_launcher(b"<html>", crc32fast::hash(b"<html>")));
      }

      #[test]
      fn replaces_a_file_through_old() {
         let dir = std::env::temp_dir().join(format!("sunbird-replace-{}", std::process::id()));
         let _ = std::fs::remove_dir_all(&dir);
         std::fs::create_dir_all(&dir).unwrap();
         let dest = dir.join("HaloCordPhoenix.exe");
         let fresh = dir.join("HaloCordPhoenix.exe.1.new");
         std::fs::write(&dest, "old").unwrap();
         std::fs::write(&fresh, "new").unwrap();
         super::replace(&dest, &fresh).unwrap();
         assert_eq!(std::fs::read_to_string(&dest).unwrap(), "new");
         assert!(!fresh.exists() && !dir.join("HaloCordPhoenix.exe.old").exists());
         // Without a fresh file it fails, and the current one goes back.
         assert!(super::replace(&dest, &fresh).is_err());
         assert_eq!(std::fs::read_to_string(&dest).unwrap(), "new");
         std::fs::remove_dir_all(&dir).unwrap();
      }

      #[test]
      fn reads_auto_update_from_launcher_conf() {
         assert!(super::auto_update_in(""));
         assert!(super::auto_update_in("onboarded=true\nauto_update=true\n"));
         assert!(!super::auto_update_in(
            "onboarded=true\nauto_start=true\nauto_update=false\n"
         ));
         assert!(!super::auto_update_in("auto_update = false\r\n"));
      }

      #[test]
      fn reads_and_saves_the_channel() {
         use super::Channel;

         assert_eq!(Channel::from_conf(""), Channel::Stable);
         assert_eq!(
            Channel::from_conf("auto_update=true\r\nchannel = prerelease\r\n"),
            Channel::Prerelease
         );
         assert_eq!(Channel::from_conf("channel=nightly\n"), Channel::Stable);
         assert_eq!(
            super::with_channel("onboarded=true\nchannel=stable\n", Channel::Prerelease),
            "onboarded=true\nchannel=prerelease\n"
         );
         assert_eq!(Channel::Stable.base("https://a.test"), "https://a.test");
         assert_eq!(
            Channel::Prerelease.base("https://a.test"),
            "https://a.test/prerelease"
         );
         assert_eq!(Channel::of_version("2026.12.07.1200-abc1234-dev.42"), Channel::Prerelease);
         assert_eq!(
            Channel::of_version("2026.12.07.1200-abc1234-pre.3"),
            Channel::Prerelease
         );
         assert_eq!(
            Channel::of_version("2026.12.07.1200-abc1234"),
            Channel::Stable
         );
         let args = |list: &[&str]| {
            list
               .iter()
               .map(std::ffi::OsString::from)
               .collect::<Vec<_>>()
               .into_iter()
               .peekable()
         };
         let mut given = args(&["--channel", "prerelease", "--uninstall"]);
         assert_eq!(
            super::channel_arg(&mut given).unwrap(),
            Some(Channel::Prerelease)
         );
         assert_eq!(given.next().as_deref(), Some("--uninstall".as_ref()));
         assert_eq!(super::channel_arg(&mut args(&["--", "x"])).unwrap(), None);
         assert!(super::channel_arg(&mut args(&["--channel", "beta"])).is_err());
         assert!(super::channel_arg(&mut args(&["--channel"])).is_err());

         let mut given = args(&["--discord", "C:\\Canary", "--", "x"]);
         assert_eq!(
            super::discord_arg(&mut given).unwrap(),
            Some("C:\\Canary".into())
         );
         assert_eq!(given.next().as_deref(), Some("--".as_ref()));
         assert_eq!(super::discord_arg(&mut args(&["x.dll"])).unwrap(), None);
         assert!(super::discord_arg(&mut args(&["--discord"])).is_err());
         assert!(super::discord_arg(&mut args(&["--discord", ""])).is_err());
      }

      #[test]
      fn takes_a_wait_pid() {
         let args = |list: &[&str]| {
            list
               .iter()
               .map(std::ffi::OsString::from)
               .collect::<Vec<_>>()
               .into_iter()
               .peekable()
         };
         let mut given = args(&["--wait-pid", "4242", "--uninstall"]);
         assert_eq!(super::wait_pid(&mut given).unwrap(), Some(4242));
         assert_eq!(given.next().as_deref(), Some("--uninstall".as_ref()));
         assert_eq!(super::wait_pid(&mut args(&["--", "x"])).unwrap(), None);
         assert!(super::wait_pid(&mut args(&["--wait-pid", "nope"])).is_err());
         assert!(super::wait_pid(&mut args(&["--wait-pid"])).is_err());
      }

      #[test]
      fn waits_for_a_process_to_exit() {
         let started = std::time::Instant::now();
         super::wait_for_exit(u32::MAX, std::time::Duration::from_secs(15));
         assert!(started.elapsed() < std::time::Duration::from_secs(1));
         let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 2 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
         super::wait_for_exit(child.id(), std::time::Duration::from_secs(15));
         assert!(child.try_wait().unwrap().is_some());
      }

      #[test]
      fn allows_https_or_localhost_sites() {
         for ok in [
            "https://assets.sunbird.tools",
            "http://127.0.0.1:8765",
            "http://localhost",
            "http://localhost/x",
         ] {
            assert!(super::site_allowed(ok), "{ok}");
         }
         for bad in [
            "http://assets.sunbird.tools",
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "ftp://x",
         ] {
            assert!(!super::site_allowed(bad), "{bad}");
         }
      }
   }
}
