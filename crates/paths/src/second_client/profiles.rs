//! The original second profile stays in Native. New windows are its siblings,
//! even when opened from another secondary window.
use super::{
   BUSY,
   Duration,
   File,
   HOME,
   Instant,
   LAUNCHER,
   MARK,
   OpenOptions,
   PROFILE,
   Path,
   PathBuf,
   Result,
   directory,
   env,
   fs,
   io,
   plain,
   windows,
};

pub(super) const PROFILES: &str = "HaloCordProfiles";
const LAUNCH_LOCK: &str = "launch.lock";
const WRITE_LOCK: &str = "profile-write.lock";
const LABEL: &str = "label.txt";
const BAD_NAME: &str = "Use up to 32 characters on one line.";
const NO_ROOM: &str = "No more profile numbers are available.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientState {
   Closed,
   Starting,
   Hidden,
   Minimized,
   Open,
   Unavailable,
}

#[derive(Clone, Debug)]
pub struct Client {
   pub number:   u32,
   pub label:    String,
   pub state:    ClientState,
   pub current:  bool,
   pub identity: Option<ProfileIdentity>,
}

// Numbers can be reused. Bind a manager row to the directory and its
// ownership marker, without retaining an OS handle while the page is idle.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ProfileIdentity {
   root:   FileId,
   marker: FileId,
}

impl std::fmt::Debug for ProfileIdentity {
   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      f.write_str("ProfileIdentity")
   }
}

type FileId = (u64, [u8; 16]);
const CHANGED: &str = "This profile has changed or moved. Refresh the list and try again.";

fn file_id(file: &File) -> Result<FileId> {
   use std::os::windows::io::AsRawHandle as _;

   use windows_sys::Win32::Storage::FileSystem::{
      FILE_ID_INFO,
      FileIdInfo,
      GetFileInformationByHandleEx,
   };
   let mut info = FILE_ID_INFO::default();
   // SAFETY: The borrowed handle remains open for the synchronous call.
   // The buffer and its size both describe the FileIdInfo result.
   let ok = unsafe {
      GetFileInformationByHandleEx(
         file.as_raw_handle(),
         FileIdInfo,
         (&raw mut info).cast(),
         u32::try_from(size_of::<FILE_ID_INFO>()).unwrap(),
      )
   };
   if ok == 0 || info.FileId.Identifier == [0; 16] {
      return Err(PROFILE);
   }
   Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileKey {
   number:   u32,
   identity: Option<ProfileIdentity>,
}

impl Client {
   #[must_use]
   pub const fn key(&self) -> ProfileKey {
      ProfileKey {
         number:   self.number,
         identity: self.identity,
      }
   }
}

/// Holds the container, profile and ownership marker against renames
/// during one explicit action. The launch/write locks still serialise writes.
#[must_use]
pub struct ProfileGuard {
   _container: File,
   _root:      File,
   _marker:    File,
}

impl ProfileKey {
   /// Capture the identity while the launcher still owns its reservation.
   /// A folder number alone can later refer to a different login.
   pub(super) fn reserved(root: &Path, number: u32) -> Result<(Self, ProfileGuard)> {
      let container =
         crate::open_entry(root.parent().ok_or(PROFILE)?, true).map_err(|_| PROFILE)?;
      let (directory, marker, identity) = identify(root)?;
      Ok((
         Self {
            number,
            identity: Some(identity),
         },
         ProfileGuard {
            _container: container,
            _root:      directory,
            _marker:    marker,
         },
      ))
   }

   #[must_use]
   pub const fn number(self) -> u32 {
      self.number
   }

   pub fn hold(self) -> Result<ProfileGuard> {
      self.hold_in(&context()?.0)
   }

   fn hold_in(self, local: &Path) -> Result<ProfileGuard> {
      let expected = self.identity.ok_or(CHANGED)?;
      let container = local.join(PROFILES);
      let parent = crate::open_entry(&container, true).map_err(|_| CHANGED)?;
      let root = container.join(folder(self.number)?);
      let (guard, marker, actual) = identify(&root).map_err(|_| CHANGED)?;
      if actual != expected {
         return Err(CHANGED);
      }
      Ok(ProfileGuard {
         _container: parent,
         _root:      guard,
         _marker:    marker,
      })
   }
}

fn identify(root: &Path) -> Result<(File, File, ProfileIdentity)> {
   let guard = crate::open_entry(root, true).map_err(|_| PROFILE)?;
   let marker = crate::file_guard(&root.join(MARK))
      .map_err(|_| PROFILE)?
      .ok_or(PROFILE)?;
   let identity = ProfileIdentity {
      root:   file_id(&guard)?,
      marker: file_id(&marker)?,
   };
   Ok((guard, marker, identity))
}

fn folder(number: u32) -> Result<String> {
   match number {
      0 | 1 => Err(PROFILE),
      2 => Ok("Native".into()),
      n => Ok(format!("Native-{n}")),
   }
}

pub(super) fn parse(name: &str) -> Option<u32> {
   if name == "Native" {
      return Some(2);
   }
   let n = name.strip_prefix("Native-")?.parse().ok()?;
   (folder(n).ok()? == name).then_some(n)
}

fn registered(root: &Path) -> Result<bool> {
   Ok(plain(root, true)? && plain(&root.join(MARK), false)?)
}

pub(super) fn existing(local: &Path, number: u32) -> Result<(PathBuf, File)> {
   let parent = local.join(PROFILES);
   let root = parent.join(folder(number)?);
   if !plain(&parent, true)? || !registered(&root)? {
      return Err(PROFILE);
   }
   let guard = lock(&root, LAUNCH_LOCK, Duration::ZERO)?;
   Ok((root, guard))
}

fn resolve(local: &Path, secondary: bool) -> Result<(PathBuf, u32)> {
   if !local.is_absolute() || !plain(local, true)? {
      return Err(PROFILE);
   }
   let root = local.parent().ok_or(PROFILE)?;
   let container = root.parent().ok_or(PROFILE)?;
   let nested = container.ends_with(PROFILES) && local.ends_with("Local");
   if !secondary {
      return if nested {
         Err(PROFILE)
      } else {
         Ok((local.into(), 1))
      };
   }
   let n = root
      .file_name()
      .and_then(|s| s.to_str())
      .and_then(parse)
      .ok_or(PROFILE)?;
   let original = container.parent().ok_or(PROFILE)?;
   if !nested || !plain(original, true)? || !plain(container, true)? || !registered(root)? {
      return Err(PROFILE);
   }
   Ok((original.into(), n))
}

pub(super) fn context() -> Result<(PathBuf, u32)> {
   let local = env::var_os("LOCALAPPDATA").ok_or(PROFILE)?;
   resolve(Path::new(&local), super::is_secondary())
}

fn lock(root: &Path, name: &str, wait: Duration) -> Result<File> {
   let path = root.join(name);
   plain(&path, false)?;
   let guard = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(path)
      .map_err(|_| PROFILE)?;
   let until = Instant::now() + wait;
   loop {
      match guard.try_lock() {
         Ok(()) => return Ok(guard),
         Err(fs::TryLockError::WouldBlock) if Instant::now() < until => {
            std::thread::sleep(Duration::from_millis(50));
         },
         Err(fs::TryLockError::WouldBlock) => return Err(BUSY),
         Err(fs::TryLockError::Error(_)) => return Err(PROFILE),
      }
   }
}

pub(super) fn write_lock(root: &Path, wait: Duration) -> Result<File> {
   lock(root, WRITE_LOCK, wait)
}

pub(super) fn setup_open_lock(local: &Path) -> Result<File> {
   let parent = local.join(PROFILES);
   directory(&parent)?;
   lock(&parent, "open-window.lock", Duration::ZERO)
}

// Keep the main lock outside the folder that startup may be migrating.
// The other profiles use their own locks below this directory.
pub(super) fn main_write_lock(local: &Path, wait: Duration) -> Result<File> {
   let container = local.join(PROFILES);
   directory(&container)?;
   write_lock(&container, wait)
}

// The primary launcher keeps an exclusive lock while publishing a build.
// Several peers may copy it at once, but never partway through that write.
pub(super) fn main_read_lock(local: &Path) -> Result<File> {
   let container = local.join(PROFILES);
   directory(&container)?;
   let path = container.join(WRITE_LOCK);
   plain(&path, false)?;
   let file = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(path)
      .map_err(|_| PROFILE)?;
   file.try_lock_shared().map_err(|error| {
      match error {
         fs::TryLockError::WouldBlock => BUSY,
         fs::TryLockError::Error(_) => PROFILE,
      }
   })?;
   Ok(file)
}

pub(super) fn launch_root() -> Result<PathBuf> {
   let (base, number) = context()?;
   Ok(base.join(PROFILES).join(folder(number)?))
}

fn allocate(parent: &Path) -> Result<PathBuf> {
   // create_dir is the reservation. Two different processes choosing New
   // must never both take an existing signed-in profile.
   for n in 2..=u32::MAX {
      let path = parent.join(folder(n)?);
      match fs::create_dir(&path) {
         Ok(()) => return Ok(path),
         Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
         Err(_) => return Err(PROFILE),
      }
   }
   Err(NO_ROOM)
}

pub(super) fn claim(local: &Path, number: Option<u32>) -> Result<(PathBuf, File)> {
   let parent = local.join(PROFILES);
   directory(&parent)?;
   let root = match number {
      Some(n) => {
         let root = parent.join(folder(n)?);
         directory(&root)?;
         root
      },
      None => allocate(&parent)?,
   };
   let marker = root.join(MARK);
   if !plain(&marker, false)? {
      if fs::read_dir(&root).map_err(|_| PROFILE)?.next().is_some() {
         return Err(PROFILE);
      }
      File::create_new(&marker).map_err(|_| PROFILE)?;
   }
   let guard = lock(&root, LAUNCH_LOCK, Duration::ZERO)?;
   Ok((root, guard))
}

fn valid_label(s: &str) -> bool {
   s.chars().count() <= 32
      && !s
         .chars()
         .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

fn set_name(local: &Path, number: u32, value: &str) -> Result<()> {
   let parent = local.join(PROFILES);
   let root = parent.join(folder(number)?);
   if !plain(&parent, true)? || !registered(&root)? {
      return Err(PROFILE);
   }
   if !valid_label(value) {
      return Err(BAD_NAME);
   }
   let label = root.join(LABEL);
   plain(&label, false)?;
   let temp = root.join(format!("label-{}.tmp", std::process::id()));
   let mut file = File::create_new(&temp).map_err(|_| PROFILE)?;
   let result = io::Write::write_all(&mut file, value.trim().as_bytes());
   drop(file);
   if result.and_then(|()| fs::rename(&temp, label)).is_err() {
      let _ = fs::remove_file(temp);
      return Err(PROFILE);
   }
   Ok(())
}

/// Change the local label only. The profile location and login never move.
pub fn rename(number: u32, value: &str) -> Result<()> {
   set_name(&context()?.0, number, value)
}

fn label(root: &Path) -> String {
   let path = root.join(LABEL);
   if plain(&path, false) == Ok(true) && fs::metadata(&path).is_ok_and(|m| m.len() <= 128) {
      fs::read_to_string(path)
         .ok()
         .filter(|s| valid_label(s))
         .unwrap_or_default()
   } else {
      String::new()
   }
}

fn state(root: &Path, snapshot: &windows::Snapshot) -> Result<ClientState> {
   if !registered(root)? {
      return Err(PROFILE);
   }
   let private = root.join("Local");
   let data = private.join("DiscordPhoenix");
   let app = data.join("client");
   let runtime = private.join(HOME);
   for directory in [&private, &data, &app, &runtime] {
      plain(directory, true)?;
   }
   for name in [LAUNCH_LOCK, WRITE_LOCK] {
      let lock_path = root.join(name);
      if plain(&lock_path, false)? {
         let file = File::open(lock_path).map_err(|_| PROFILE)?;
         match file.try_lock_shared() {
            Ok(()) => (),
            Err(fs::TryLockError::WouldBlock) => return Ok(ClientState::Starting),
            Err(fs::TryLockError::Error(_)) => return Err(PROFILE),
         }
      }
   }
   if let Some((_, state)) = snapshot.client(&app) {
      return Ok(state);
   }
   if snapshot.launcher(&runtime.join(LAUNCHER)) {
      return Ok(ClientState::Starting);
   }
   Ok(ClientState::Closed)
}

fn inventory(local: &Path, current: u32, snapshot: &windows::Snapshot) -> Result<Vec<Client>> {
   let mut clients = vec![Client {
      number:   1,
      identity: None,
      label:    "Main".into(),
      current:  current == 1,
      state:    if current == 1 {
         ClientState::Open
      } else {
         super::observed_main(local, current, snapshot).map_or(ClientState::Unavailable, |main| {
            snapshot.client(&main.app).map_or_else(
               || {
                  if snapshot.uses_main(&main) {
                     ClientState::Starting
                  } else {
                     ClientState::Closed
                  }
               },
               |(_, state)| state,
            )
         })
      },
   }];
   let parent = local.join(PROFILES);
   if plain(&parent, true)? {
      let _container = crate::open_entry(&parent, true).map_err(|_| PROFILE)?;
      for item in fs::read_dir(parent).map_err(|_| PROFILE)? {
         let Ok(item) = item else { continue };
         let Some(n) = item.file_name().to_str().and_then(parse) else {
            continue;
         };
         let root = item.path();
         let (identity, state, label) = match identify(&root) {
            Ok((_dir, _marker, identity)) => {
               state(&root, snapshot).map_or_else(
                  |_| (None, ClientState::Unavailable, String::new()),
                  |status| (Some(identity), status, label(&root)),
               )
            },
            Err(_) => (None, ClientState::Unavailable, String::new()),
         };
         clients.push(Client {
            number: n,
            identity,
            label,
            current: current == n,
            state,
         });
      }
   }
   clients.sort_unstable_by_key(|client| client.number);
   Ok(clients)
}

/// Called on a worker only when the user opens or refreshes Clients.
pub fn list() -> Result<Vec<Client>> {
   let (local, current) = context()?;
   inventory(&local, current, &windows::Snapshot::capture()?)
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::tests::Fixture;

   #[test]
   fn profile_names_are_canonical_and_stable() {
      assert_eq!(folder(2).unwrap(), "Native");
      for n in [2, 3, 121, 1000, u32::MAX] {
         assert_eq!(parse(&folder(n).unwrap()), Some(n));
      }
      for invalid in [
         "Native-2",
         "Native-1",
         "Native-03",
         "Native-+3",
         "Native-3/..",
         "Local",
      ] {
         assert_eq!(parse(invalid), None);
      }
   }

   #[test]
   fn clients_from_a_child_are_siblings_and_names_never_become_paths() {
      let f = Fixture::new();
      let (second, lock) = claim(&f.0, None).unwrap();
      let local = second.join("Local");
      fs::create_dir(&local).unwrap();
      assert_eq!(resolve(&local, true).unwrap(), (f.0.clone(), 2));
      assert_eq!(resolve(&local, false), Err(PROFILE));
      assert_eq!(resolve(&f.0, true), Err(PROFILE));
      let (third, _guard) = claim(&f.0, None).unwrap();
      assert_eq!(third, f.0.join("HaloCordProfiles/Native-3"));
      set_name(&f.0, 2, "  Studio  ").unwrap();
      assert_eq!(set_name(&f.0, 2, "mix\nup"), Err(BAD_NAME));
      assert_eq!(set_name(&f.0, 2, &"😀".repeat(33)), Err(BAD_NAME));
      assert_eq!(set_name(&f.0, 1, "Main"), Err(PROFILE));
      let snapshot = windows::Snapshot::default();
      let rows = inventory(&f.0, 2, &snapshot).unwrap();
      assert_eq!(rows.len(), 3);
      assert_eq!(rows[1].state, ClientState::Starting);
      assert!(rows[1].current);
      assert_eq!(rows[1].label, "Studio");
      drop(lock);
      set_name(&f.0, 2, "").unwrap();
      assert_eq!(state(&second, &snapshot), Ok(ClientState::Closed));
      assert_eq!(label(&second), "");
   }

   #[test]
   fn launch_lock_keeps_show_unavailable_until_readiness() {
      let f = Fixture::new();
      let (root, guard) = claim(&f.0, Some(2)).unwrap();
      let image = root.join("Local/DiscordPhoenix/client/DiscordDevelopment.exe");
      for status in [ClientState::Hidden, ClientState::Minimized] {
         let snapshot = windows::Snapshot::with_client(image.clone(), status);
         assert_eq!(state(&root, &snapshot), Ok(ClientState::Starting));
      }
      drop(guard);
      let snapshot = windows::Snapshot::with_client(image, ClientState::Hidden);
      assert_eq!(state(&root, &snapshot), Ok(ClientState::Hidden));
   }

   #[test]
   fn concurrent_new_windows_cannot_share_a_folder() {
      let f = Fixture::new();
      let start = std::sync::Barrier::new(12);
      let mut roots = std::thread::scope(|scope| {
         let jobs: [_; 12] = std::array::from_fn(|_| {
            scope.spawn(|| {
               start.wait();
               claim(&f.0, None).unwrap().0
            })
         });
         jobs
            .into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
      });
      roots.sort();
      roots.dedup();
      assert_eq!(roots.len(), 12);
   }

   #[test]
   fn stale_rows_never_recreate_or_change_a_replacement_profile() {
      let f = Fixture::new();
      let snapshot = windows::Snapshot::default();
      let pick = || inventory(&f.0, 1, &snapshot).unwrap()[1].key();
      let root = claim(&f.0, Some(2)).unwrap().0;
      let old = pick();
      assert_eq!(ProfileKey::reserved(&root, 2).unwrap().0, old);
      let moved = f.0.join("retired");
      {
         let _selected = old.hold_in(&f.0).unwrap();
         assert!(fs::rename(&root, &moved).is_err());
         assert!(fs::rename(root.join(MARK), root.join("old")).is_err());
         set_name(&f.0, 2, "Personal").unwrap();
         assert_eq!(old, pick());
      }
      fs::rename(&root, &moved).unwrap();
      assert_eq!(old.hold_in(&f.0).err(), Some(CHANGED));
      assert!(!root.exists());
      drop(claim(&f.0, Some(2)).unwrap());
      let replacement = pick();
      assert_ne!(old, replacement);
      assert_eq!(old.hold_in(&f.0).err(), Some(CHANGED));
      assert_eq!(label(&root), "");
      drop(replacement.hold_in(&f.0).unwrap());
      fs::rename(root.join(MARK), root.join("old")).unwrap();
      File::create_new(root.join(MARK)).unwrap();
      assert_eq!(replacement.hold_in(&f.0).err(), Some(CHANGED));
      drop(pick().hold_in(&f.0).unwrap());
   }

   #[test]
   fn ambiguous_rows_have_no_live_actions() {
      let f = Fixture::new();
      let root = claim(&f.0, Some(2)).unwrap().0;
      fs::hard_link(root.join(MARK), root.join("alias")).unwrap();
      let rows = inventory(&f.0, 1, &windows::Snapshot::default()).unwrap();
      assert_eq!(rows[1].state, ClientState::Unavailable);
      for row in rows {
         assert_eq!(row.key().hold_in(&f.0).err(), Some(CHANGED));
      }
   }

   #[test]
   fn lists_large_libraries_from_one_snapshot() {
      let f = Fixture::new();
      for number in 2..=121 {
         drop(claim(&f.0, Some(number)).unwrap());
      }
      let last = f.0.join(PROFILES).join(folder(121).unwrap());
      let _starting = write_lock(&last, Duration::ZERO).unwrap();
      let rows = inventory(&f.0, 1, &windows::Snapshot::default()).unwrap();
      assert_eq!(rows.len(), 121);
      assert!(rows[0].current);
      for (number, row) in (2..121).zip(&rows[1..120]) {
         assert_eq!(row.number, number);
         assert_eq!(row.state, ClientState::Closed);
      }
      assert_eq!(rows[120].number, 121);
      assert_eq!(rows[120].state, ClientState::Starting);
   }
}
