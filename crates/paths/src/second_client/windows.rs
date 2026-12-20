//! Identify the native client and its runtime by their full paths.
use std::{
   collections::HashMap,
   ffi::{
      OsStr,
      OsString,
   },
   os::windows::ffi::OsStringExt,
   path::{
      Component,
      Path,
      PathBuf,
      Prefix,
   },
};

use windows_sys::Win32::{
   Foundation::{
      CloseHandle,
      ERROR_INSUFFICIENT_BUFFER,
      ERROR_NO_MORE_FILES,
      GetLastError,
      HANDLE,
      HWND,
      INVALID_HANDLE_VALUE,
      LPARAM,
   },
   System::{
      Diagnostics::ToolHelp::{
         CreateToolhelp32Snapshot,
         MODULEENTRY32W,
         Module32FirstW,
         Module32NextW,
         PROCESSENTRY32W,
         Process32FirstW,
         Process32NextW,
         TH32CS_SNAPMODULE,
         TH32CS_SNAPMODULE32,
         TH32CS_SNAPPROCESS,
      },
      Threading::{
         OpenProcess,
         PROCESS_QUERY_LIMITED_INFORMATION,
         QueryFullProcessImageNameW,
      },
   },
   UI::WindowsAndMessaging::{
      EnumWindows,
      GetClassNameW,
      GetForegroundWindow,
      SetForegroundWindow,
      SendMessageTimeoutW,
      WM_NULL,
      SMTO_BLOCK, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT,
      GetWindowThreadProcessId,
      IsIconic,
      IsWindowVisible,
      SW_SHOWNA,
      SW_SHOWNOACTIVATE,
      ShowWindowAsync,
   },
};

use super::{
   ClientState,
   LAUNCHER,
   Result,
   START,
   is_client_name,
};

struct Search<'a> {
   image:            &'a Path,
   expected_runtime: Option<&'a Path>,
   visible:          HWND,
   hidden:           HWND,
   minimized:        HWND,
}

impl Search<'_> {
   fn matches_image(&self, image: &Path) -> bool {
      same_path(image, self.image)
   }

   fn responsive_window(&self, responds: impl FnOnce(HWND) -> bool) -> bool {
      [self.visible, self.minimized, self.hidden]
         .into_iter()
         .find(|window| !window.is_null())
         .is_some_and(responds)
   }
}

unsafe extern "system" fn inspect(window: HWND, context: LPARAM) -> i32 {
   // SAFETY: Enumeration is synchronous and the caller owns Search throughout.
   let search = unsafe { &mut *(context as *mut Search<'_>) };
   let Some(owner) = native_window_owner(window) else {
      return 1;
   };
   if matches_process(owner, search) {
      // SAFETY: Recheck visibility after checking the process and modules.
      if unsafe { IsWindowVisible(window) } != 0 {
         // SAFETY: Read the OS state of the same enumerated window. A
         // minimised client is still running, but is eligible for Show.
         if unsafe { IsIconic(window) } != 0 {
            search.minimized = window;
            return 1;
         }
         search.visible = window;
         return 0;
      }
      search.hidden = window;
   }
   1
}

fn native_window_owner(window: HWND) -> Option<u32> {
   let mut owner = 0;
   let mut class = [0_u16; 64];
   // SAFETY: The OS supplied the handle and the buffer has 64 units.
   let len = unsafe { GetClassNameW(window, class.as_mut_ptr(), 64) };
   // Match the same class as runtime-desktop's native window integration.
   if len != 11 || !class[..11].iter().copied().eq("Zed::Window".encode_utf16()) {
      return None;
   }
   // SAFETY: The query tolerates a window closing during enumeration.
   (unsafe { GetWindowThreadProcessId(window, &raw mut owner) } != 0).then_some(owner)
}

fn matches_process(owner: u32, search: &Search<'_>) -> bool {
   // SAFETY: Query-only access, never a process write or a window activation.
   let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner) };
   if process.is_null() {
      return false;
   }
   // Keep the process handle alive while taking its module snapshot so its
   // process ID cannot be reused between queries.
   let matches = process_image(process).is_some_and(|path| search.matches_image(&path))
      && search
         .expected_runtime
         .is_none_or(|runtime| has_loaded_runtime(owner, runtime));
   // SAFETY: Release the query handle opened above exactly once.
   unsafe { CloseHandle(process) };
   matches
}

fn process_image(process: HANDLE) -> Option<PathBuf> {
   let mut buffer = [0_u16; 1024];
   let mut len = 1024;
   // SAFETY: The process handle is live and len starts at the buffer's
   // capacity.
   if unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len) } != 0 {
      return Some(OsString::from_wide(&buffer[..len as usize]).into());
   }
   // SAFETY: Read the last error from the failed image query above.
   if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
      return None;
   }
   let mut len = 32_768;
   let mut buffer = vec![0_u16; len as usize];
   // SAFETY: The process handle is live and the heap buffer holds len units.
   (unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len) } != 0)
      .then(|| OsString::from_wide(&buffer[..len as usize]).into())
}

fn has_loaded_runtime(owner: u32, expected_runtime: &Path) -> bool {
   let Ok(size) = u32::try_from(size_of::<MODULEENTRY32W>()) else {
      return false;
   };
   // SAFETY: This is a read-only snapshot of modules for the window's process.
   let snapshot =
      unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, owner) };
   if snapshot == INVALID_HANDLE_VALUE {
      // A changing module list can fail the snapshot during startup. Let the
      // caller's bounded readiness poll try again.
      return false;
   }
   let mut entry = MODULEENTRY32W {
      dwSize: size,
      ..Default::default()
   };
   // SAFETY: The snapshot is valid and the entry carries its ABI size.
   let mut more = unsafe { Module32FirstW(snapshot, &raw mut entry) };
   let mut found = false;
   while more != 0 {
      if matches_module(&entry, owner, expected_runtime) {
         found = true;
         break;
      }
      // SAFETY: The snapshot and entry remain valid for the next read.
      more = unsafe { Module32NextW(snapshot, &raw mut entry) };
   }
   // SAFETY: Release the module snapshot exactly once.
   unsafe { CloseHandle(snapshot) };
   found
}

fn matches_module(entry: &MODULEENTRY32W, owner: u32, expected_runtime: &Path) -> bool {
   if entry.th32ProcessID != owner {
      return false;
   }
   // A path that fills the fixed buffer may have been truncated.
   let path = &entry.szExePath[..entry.szExePath.len() - 1];
   path
      .iter()
      .position(|&unit| unit == 0)
      .is_some_and(|end| matches_path(&path[..end], expected_runtime))
}

fn matches_path(reported: &[u16], expected: &Path) -> bool {
   same_path(Path::new(&OsString::from_wide(reported)), expected)
}

fn same_path(reported: &Path, expected: &Path) -> bool {
   let mut reported = reported.components();
   let mut expected = expected.components();
   let (Some(Component::Prefix(left)), Some(Component::Prefix(right))) =
      (reported.next(), expected.next())
   else {
      return false;
   };
   // The launcher canonicalizes the DLL path, which may add a verbatim prefix.
   let same_prefix = match (left.kind(), right.kind()) {
      (
         Prefix::Disk(left) | Prefix::VerbatimDisk(left),
         Prefix::Disk(right) | Prefix::VerbatimDisk(right),
      ) => left.eq_ignore_ascii_case(&right),
      (
         Prefix::UNC(left_host, left_share) | Prefix::VerbatimUNC(left_host, left_share),
         Prefix::UNC(right_host, right_share) | Prefix::VerbatimUNC(right_host, right_share),
      ) => {
         left_host.eq_ignore_ascii_case(right_host) && left_share.eq_ignore_ascii_case(right_share)
      },
      _ => left.as_os_str().eq_ignore_ascii_case(right.as_os_str()),
   };
   if !same_prefix {
      return false;
   }
   loop {
      match (reported.next(), expected.next()) {
         (None, None) => return true,
         (Some(left), Some(right))
            if left == right
               || matches!((left, right), (Component::Normal(a), Component::Normal(b)) if a.eq_ignore_ascii_case(b)) =>
            {},
         _ => return false,
      }
   }
}

fn nested_client_app(app: &Path) -> Option<PathBuf> {
   // The secondary launcher resolves client/app before client itself.
   app.file_name()
      .filter(|name| name.eq_ignore_ascii_case("client"))
      .map(|_| app.join("app"))
}

fn is_client_in(image: &Path, app: &Path) -> bool {
   image.file_name().is_some_and(is_client_name)
      && image.parent().is_some_and(|parent| same_path(parent, app))
}

struct Process {
   image: PathBuf,
   state: ClientState,
}

#[derive(Default)]
pub(super) struct Snapshot {
   processes:        HashMap<u32, Process>,
   unreadable_image: bool,
}

impl Snapshot {
   pub(super) fn capture() -> Result<Self> {
      let mut found =
         processes(|name| name.eq_ignore_ascii_case(LAUNCHER) || is_client_name(name))?;
      // SAFETY: EnumWindows passes the pointer to this stack value
      // synchronously.
      if unsafe { EnumWindows(Some(collect_window), (&raw mut found) as LPARAM) } == 0 {
         return Err(START);
      }
      Ok(found)
   }

   pub(super) fn client(&self, app: &Path) -> Option<(&Path, ClientState)> {
      let nested = nested_client_app(app);
      self
         .processes
         .values()
         .filter(|process| {
            is_client_in(&process.image, app)
               || nested
                  .as_deref()
                  .is_some_and(|app| is_client_in(&process.image, app))
         })
         .max_by_key(|process| {
            match process.state {
               ClientState::Open => 3,
               ClientState::Minimized => 2,
               ClientState::Hidden => 1,
               _ => 0,
            }
         })
         .map(|process| (process.image.as_path(), process.state))
   }

   /// Include processes that have not created a window yet, even on
   /// previous builds whose files have already been removed by Update.
   pub(super) fn uses_main(&self, main: &super::origin::Origin) -> bool {
      self.client(&main.app).is_some()
         || self.processes.values().any(|process| {
            process.image.file_name().is_some_and(is_client_name)
               && process
                  .image
                  .parent()
                  .is_some_and(|build| super::origin::shares_channel(main, build))
         })
   }

   pub(super) fn launcher(&self, path: &Path) -> bool {
      self
         .processes
         .values()
         .any(|proc| same_path(&proc.image, path))
   }

   /// A write needs a positive answer when ruling out active processes.
   pub(super) const fn require_readable_images(&self) -> Result<()> {
      if self.unreadable_image {
         Err(START)
      } else {
         Ok(())
      }
   }
}

unsafe extern "system" fn collect_window(window: HWND, context: LPARAM) -> i32 {
   // SAFETY: Enumeration is synchronous and capture owns the snapshot.
   let found = unsafe { &mut *(context as *mut Snapshot) };
   if let Some(owner) = native_window_owner(window)
      && let Some(process) = found.processes.get_mut(&owner)
   {
      // SAFETY: Both are read-only queries on the enumerated window.
      let (visible, minimized) = unsafe { (IsWindowVisible(window) != 0, IsIconic(window) != 0) };
      process.state = window_state(process.state, visible, minimized);
   }
   1
}

fn window_state(previous: ClientState, visible: bool, minimized: bool) -> ClientState {
   if previous == ClientState::Open || (visible && !minimized) {
      ClientState::Open
   } else if previous == ClientState::Minimized || visible {
      ClientState::Minimized
   } else {
      ClientState::Hidden
   }
}

fn processes(include: impl Fn(&OsStr) -> bool) -> Result<Snapshot> {
   let mut entry = PROCESSENTRY32W {
      dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(|_| START)?,
      ..Default::default()
   };
   // SAFETY: This snapshot contains process metadata only.
   let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
   if snapshot == INVALID_HANDLE_VALUE {
      return Err(START);
   }
   let mut found = Snapshot::default();
   // SAFETY: The snapshot is valid and the struct carries its ABI size.
   let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) };
   let result = loop {
      if more == 0 {
         // SAFETY: Immediately read the last enumeration result on this thread.
         break if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
            Ok(found)
         } else {
            Err(START)
         };
      }
      let end = entry
         .szExeFile
         .iter()
         .position(|c| *c == 0)
         .unwrap_or(entry.szExeFile.len());
      if include(&OsString::from_wide(&entry.szExeFile[..end])) {
         found.read_process(entry.th32ProcessID);
      }
      // SAFETY: Same snapshot and entry, still live.
      more = unsafe { Process32NextW(snapshot, &raw mut entry) };
   };
   // SAFETY: Release our snapshot exactly once.
   unsafe { CloseHandle(snapshot) };
   result
}

impl Snapshot {
   fn read_process(&mut self, owner: u32) {
      // SAFETY: A read-only query handle to a process from the snapshot.
      let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner) };
      if process.is_null() {
         // The process might have exited and started its successor since the
         // snapshot. Do not conclude that the profile is idle on this sample.
         self.unreadable_image = true;
         return;
      }
      let image = process_image(process);
      // SAFETY: Release the query handle exactly once.
      unsafe { CloseHandle(process) };
      if let Some(image) = image {
         self.processes.insert(owner, Process {
            image,
            state: ClientState::Starting,
         });
      } else {
         self.unreadable_image = true;
      }
   }
}

fn locate<'a>(image: &'a Path, expected_runtime: Option<&'a Path>) -> super::Result<Search<'a>> {
   let mut search = Search {
      image,
      expected_runtime,
      visible: std::ptr::null_mut(),
      hidden: std::ptr::null_mut(),
      minimized: std::ptr::null_mut(),
   };
   // SAFETY: EnumWindows calls inspect with the unique pointer to our stack
   // value.
   let complete = unsafe { EnumWindows(Some(inspect), (&raw mut search) as LPARAM) };
   if complete == 0 && search.visible.is_null() {
      return Err(super::START);
   }
   Ok(search)
}

/// A tray window also releases the launch lock so Show can bring it back.
/// All three states require the exact prepared image and loaded runtime.
pub(super) fn ready(image: &Path, expected_runtime: &Path) -> super::Result<bool> {
   let found = locate(image, Some(expected_runtime))?;
   Ok(found.responsive_window(responds))
}

// A window can be created before startup stalls. WM_NULL observes the
// message loop without changing focus or sending input. Never wait forever.
fn responds(window: HWND) -> bool {
   let Some(owner) = native_window_owner(window) else { return false };
   // SAFETY: a single top-level client window, no data passed in either
   // direction. Discard a response if the owner exited during the call.
   let answered = unsafe {
      SendMessageTimeoutW(
         window, WM_NULL, 0, 0,
         SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 500, std::ptr::null_mut(),
      )
   };
   answered != 0 && native_window_owner(window) == Some(owner)
}

/// Used only from the manager's explicit Switch button. Show, startup,
/// Setup and CLI retries never request activation. If the user moved to
/// another app while the manager was busy, leave that app in front.
pub(super) fn switch_visible(image: &Path) -> Result<()> {
   const CHANGED: &str = "Couldn’t switch windows. Check the taskbar or refresh the list.";
   let found = locate(image, None)?;
   let target = found.visible;
   if target.is_null() || !responds(target) {
      return Err(CHANGED);
   }
   let owner = native_window_owner(target).ok_or(CHANGED)?;
   if !matches_process(owner, &found) || owner == std::process::id() {
      return Err(CHANGED);
   }
   // SAFETY: only an explicit action in this process's foreground native
   // client can ask Windows to switch to the verified, already visible peer.
   let current = unsafe { GetForegroundWindow() };
   if native_window_owner(current) != Some(std::process::id())
      || native_window_owner(target) != Some(owner)
      || unsafe { SetForegroundWindow(target) } == 0
   {
      return Err(CHANGED);
   }
   Ok(())
}

/// A user launching a second time after Close may have a tray-only window.
/// Never switch to a visible client or take keyboard focus from another app.
pub(super) fn show_inactive(image: &Path) -> super::Result<bool> {
   let found = locate(image, None)?;
   if !found.visible.is_null() {
      return Ok(false);
   }
   let (window, mode) = if !found.minimized.is_null() {
      (found.minimized, SW_SHOWNOACTIVATE)
   } else if !found.hidden.is_null() {
      (found.hidden, SW_SHOWNA)
   } else {
      return Ok(false);
   };
   // SAFETY: Only the exact Phoenix window above, in response to the
   // user's Show command. Neither mode activates the window.
   if unsafe { ShowWindowAsync(window, mode) } == 0 {
      return Err(super::START);
   }
   for _ in 0..20 {
      std::thread::sleep(std::time::Duration::from_millis(100));
      if !locate(image, None)?.visible.is_null() {
         return Ok(true);
      }
   }
   Err(super::START)
}

#[cfg(test)]
impl Snapshot {
   pub(super) fn with_client(image: PathBuf, state: ClientState) -> Self {
      Self {
         processes: HashMap::from([(1, Process { image, state })]),
         ..Self::default()
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn snapshot_distinguishes_a_rollback_client_and_launcher_by_profile_path() {
      let entry = |image: &str, state| {
         Process {
            image: image.into(),
            state,
         }
      };
      let snapshot = Snapshot {
         processes:        HashMap::from([
            (
               42,
               entry(
                  r"C:\Profiles\Native\Local\DiscordPhoenix\client\Discord.exe",
                  ClientState::Hidden,
               ),
            ),
            (
               43,
               entry(
                  r"C:\Profiles\Native-3\Local\DiscordPhoenix\client\DiscordDevelopment.exe",
                  ClientState::Open,
               ),
            ),
            (
               44,
               entry(
                  &format!(r"C:\Profiles\Native\Local\Runtime\{LAUNCHER}"),
                  ClientState::Starting,
               ),
            ),
            (
               45,
               entry(
                  r"C:\Profiles\Native-4\Local\DiscordPhoenix\client\Other.exe",
                  ClientState::Open,
               ),
            ),
         ]),
         unreadable_image: false,
      };
      let state = |app: &str| snapshot.client(Path::new(app)).map(|(_, state)| state);
      assert_eq!(
         state("c:/profiles/Native/Local/DiscordPhoenix/client"),
         Some(ClientState::Hidden)
      );
      assert_eq!(
         state("C:/Profiles/Native-3/Local/DiscordPhoenix/client"),
         Some(ClientState::Open)
      );
      assert_eq!(
         state("C:/Profiles/Native-4/Local/DiscordPhoenix/client"),
         None
      );
      assert!(snapshot.launcher(&Path::new("C:/Profiles/Native/Local/Runtime").join(LAUNCHER)));
      assert!(!snapshot.launcher(&Path::new("C:/Profiles/Native-3/Local/Runtime").join(LAUNCHER)));
   }

   #[test]
   fn readiness_includes_tray_but_never_an_absent_window() {
      let mut search = Search {
         image:            Path::new("Discord.exe"),
         expected_runtime: Some(Path::new("phoenix.dll")),
         visible: std::ptr::null_mut(),
         hidden:           std::ptr::null_mut(),
         minimized:        std::ptr::null_mut(),
      };
      assert!(!search.responsive_window(|_| true));
      search.hidden = std::ptr::dangling_mut();
      assert!(search.responsive_window(|_| true));
      search.minimized = std::mem::replace(&mut search.hidden, std::ptr::null_mut());
      assert!(search.responsive_window(|_| true));
      search.minimized = std::ptr::null_mut();
      search.visible = std::ptr::dangling_mut();
      assert!(search.responsive_window(|_| true));
      assert!(!search.responsive_window(|_| false));
   }

   #[test]
   fn open_beats_minimized_which_beats_tray_in_any_window_order() {
      for start in [ClientState::Starting, ClientState::Hidden] {
         let tray = window_state(start, false, true);
         assert_eq!(tray, ClientState::Hidden);
         let mini = window_state(tray, true, true);
         assert_eq!(mini, ClientState::Minimized);
         assert_eq!(window_state(mini, false, false), mini);
         let open = window_state(mini, true, false);
         assert_eq!(open, ClientState::Open);
         assert_eq!(window_state(open, false, true), open);
         assert_eq!(window_state(open, true, true), open);
      }
   }

   #[test]
   fn snapshot_sees_nested_client_in_each_window_state() {
      let app = Path::new(r"c:\profiles\Native\Local\DiscordPhoenix\client");
      let nested = Path::new(r"\\?\C:\Profiles\Native\Local\DiscordPhoenix\CLIENT\APP\Discord.exe");
      let other_app = Path::new(r"C:\Profiles\Native-3\Local\DiscordPhoenix\client");
      for state in [
         ClientState::Starting,
         ClientState::Hidden,
         ClientState::Minimized,
         ClientState::Open,
      ] {
         let snapshot = Snapshot {
            processes: HashMap::from([(42, Process {
               image: nested.into(),
               state,
            })]),
            ..Snapshot::default()
         };
         assert_eq!(snapshot.client(app), Some((nested, state)));
         assert_eq!(snapshot.client(other_app), None);
      }
   }

   #[test]
   fn snapshot_rejects_other_nested_locations_and_executables() {
      let app = Path::new(r"C:\Profiles\Native\Local\DiscordPhoenix\client");
      for relative in [
         r"app-old\Discord.exe",
         r"app\modules\DiscordDevelopment.exe",
         r"app\Other.exe",
      ] {
         let snapshot = Snapshot {
            processes: HashMap::from([(42, Process {
               image: app.join(relative),
               state: ClientState::Open,
            })]),
            ..Snapshot::default()
         };
         assert_eq!(snapshot.client(app), None, "{relative}");
      }
   }

   #[test]
   fn readiness_rejects_a_stale_nested_rollback_image() {
      let app = Path::new(r"C:\Profiles\Native\Local\DiscordPhoenix\client");
      let prepared = app.join("DiscordDevelopment.exe");
      let nested = app.join(r"app\Discord.exe");
      let runtime = Path::new(r"C:\Profiles\Native\Local\Runtime\phoenix.dll");
      let mut search = Search {
         image:            &prepared,
         expected_runtime: Some(runtime),
         visible: std::ptr::null_mut(),
         hidden:           std::ptr::null_mut(),
         minimized:        std::ptr::null_mut(),
      };
      assert!(search.matches_image(&prepared));
      assert!(!search.matches_image(&nested));
      assert!(!search.matches_image(&app.join(r"app\Other.exe")));
      assert!(!search.matches_image(Path::new(
         r"C:\Profiles\Native-3\Local\DiscordPhoenix\client\app\Discord.exe"
      )));

      // Reopening a tray window must still use the exact observed image.
      search.expected_runtime = None;
      search.image = &nested;
      assert!(search.matches_image(&nested));
      assert!(!search.matches_image(&prepared));
   }

   #[test]
   fn process_inventory_sees_its_windowless_test_process() {
      let exe = std::env::current_exe().unwrap();
      let snapshot = processes(|name| name.eq_ignore_ascii_case(exe.file_name().unwrap())).unwrap();
      assert!(snapshot.launcher(&exe));
      assert!(!snapshot.launcher(&exe.join("different").join(exe.file_name().unwrap())));
   }

   #[test]
   fn module_must_match_the_window_owner_and_full_runtime_path() {
      let runtime = Path::new(r"C:\Profiles\Second\Runtime\phoenix.dll");
      let mut entry = MODULEENTRY32W {
         th32ProcessID: 42,
         ..Default::default()
      };
      for (unit, path_unit) in entry
         .szExePath
         .iter_mut()
         .zip(r"\\?\c:\profiles\second\Runtime\PHOENIX.DLL".encode_utf16())
      {
         *unit = path_unit;
      }
      assert!(matches_module(&entry, 42, runtime));
      assert!(!matches_module(&entry, 43, runtime));
      assert!(!matches_module(
         &entry,
         42,
         Path::new(r"C:\Profiles\Other\Runtime\phoenix.dll")
      ));
      assert!(!matches_module(&entry, 42, Path::new("phoenix.dll")));
   }

   #[test]
   fn matches_full_unc_path_with_or_without_verbatim_prefix() {
      let reported: Vec<_> = r"\\?\UNC\host\share\Runtime\phoenix.dll"
         .encode_utf16()
         .collect();
      assert!(matches_path(
         &reported,
         Path::new(r"\\HOST\share\Runtime\phoenix.dll")
      ));
      assert!(!matches_path(
         &reported,
         Path::new(r"\\host\other\Runtime\phoenix.dll")
      ));
   }

   #[test]
   fn module_path_must_fit_in_the_snapshot() {
      let mut entry = MODULEENTRY32W {
         th32ProcessID: 42,
         ..Default::default()
      };
      let last = entry.szExePath.len() - 1;
      let full = format!(
         r"C:\{}\phoenix.dll",
         "p".repeat(last - r"C:\\phoenix.dll".len())
      );
      for (unit, path_unit) in entry.szExePath.iter_mut().zip(full.encode_utf16()) {
         *unit = path_unit;
      }
      assert!(!matches_module(&entry, 42, Path::new(&full)));
   }
}
