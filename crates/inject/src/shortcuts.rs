//! The Start Menu and Desktop shortcuts, through the shell's `IShellLinkW`.
//! A hidden PowerShell child is one of the dropper patterns Defender flags.
//!
//! HaloCord uses its own shortcuts. Older versions' redirects are repaired on removal.

use std::{
   ffi::{
      OsStr,
      OsString,
      c_void,
   },
   fs,
   os::windows::ffi::{
      OsStrExt as _,
      OsStringExt as _,
   },
   path::{
      Path,
      PathBuf,
   },
   ptr,
   slice,
};

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

impl Guid {
   #[expect(
      clippy::cast_possible_truncation,
      reason = "splits the u128 into its fields"
   )]
   const fn new(value: u128) -> Self {
      Self(
         (value >> 96) as u32,
         (value >> 80) as u16,
         (value >> 64) as u16,
         (value as u64).to_be_bytes(),
      )
   }
}

const FOLDER_PROGRAMS: Guid = Guid::new(0xA77F_5D77_2E2B_44C3_A6A2_ABA6_0105_4A51);
const FOLDER_DESKTOP: Guid = Guid::new(0xB4BF_CC3A_DB2C_424C_B029_7FE9_9A87_C641);
const FOLDER_USER_PINNED: Guid = Guid::new(0x9E39_95AB_1F9C_4F13_B827_48B2_4B6C_7174);
const SHELL_LINK: Guid = Guid::new(0x0002_1401_0000_0000_C000_0000_0000_0046);
const ISHELL_LINK_W: Guid = Guid::new(0x0002_14F9_0000_0000_C000_0000_0000_0046);
const IPERSIST_FILE: Guid = Guid::new(0x0000_010B_0000_0000_C000_0000_0000_0046);

const APARTMENT_THREADED: u32 = 2;
const INPROC_SERVER: u32 = 1;
/// `MAX_PATH`, which `GetPath` and `GetIconLocation` truncate to.
const MAX_PATH: u16 = 260;

type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;

/// `IShellLinkW`'s vtable, with the slots it does not call left as padding.
#[repr(C)]
struct ShellLink {
   query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
   _add_ref:        usize,
   release:         unsafe extern "system" fn(*mut c_void) -> u32,
   get_path:
      unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32,
   _ids:            [usize; 3],
   set_description: SetText,
   _working_dir:    [usize; 3],
   set_arguments:   SetText,
   _hotkey_show:    [usize; 4],
   get_icon:        unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> i32,
   set_icon:        unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32,
   _relative:       [usize; 2],
   set_path:        SetText,
}

/// `IPersistFile`'s vtable up to `Save`.
#[repr(C)]
struct PersistFile {
   _unknown: [usize; 5],
   load:     unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
   save:     unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32,
}

#[link(name = "ole32")]
unsafe extern "system" {
   fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
   fn CoCreateInstance(
      class: *const Guid,
      outer: *mut c_void,
      context: u32,
      interface: *const Guid,
      out: *mut *mut c_void,
   ) -> i32;
   fn CoTaskMemFree(ptr: *mut c_void);
}

#[link(name = "shell32")]
unsafe extern "system" {
   fn SHGetKnownFolderPath(
      folder: *const Guid,
      flags: u32,
      token: *mut c_void,
      path: *mut *mut u16,
   ) -> i32;
}

/// A COM object, released on drop. Every interface's vtable starts with
/// `IUnknown`, so `release` is always the third slot.
struct Com(*mut c_void);

impl Com {
   fn vtable<T>(&self) -> &T {
      // SAFETY: a COM object starts with a pointer to its vtable.
      unsafe { &**self.0.cast::<*const T>() }
   }
}

impl Drop for Com {
   fn drop(&mut self) {
      // SAFETY: the object is live and this guard holds its reference.
      unsafe { (self.vtable::<ShellLink>().release)(self.0) };
   }
}

fn check(result: i32, call: &str) -> misstep::Result<()> {
   if result < 0 {
      misstep::bail!("{call} failed ({result:#x})");
   }
   Ok(())
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
   text.as_ref().encode_wide().chain([0]).collect()
}

/// A known folder's path, which follows a OneDrive-redirected desktop.
fn known_folder(id: &Guid) -> misstep::Result<PathBuf> {
   let mut raw = ptr::null_mut::<u16>();
   // SAFETY: `raw` receives a CoTaskMem string, freed below.
   check(
      unsafe { SHGetKnownFolderPath(id, 0, ptr::null_mut(), &raw mut raw) },
      "SHGetKnownFolderPath",
   )?;
   // SAFETY: the call succeeded, so `raw` is a NUL-terminated string.
   let path = unsafe {
      let mut len = 0;
      while *raw.add(len) != 0 {
         len += 1;
      }
      OsString::from_wide(slice::from_raw_parts(raw, len))
   };
   // SAFETY: allocated by `SHGetKnownFolderPath`.
   unsafe { CoTaskMemFree(raw.cast()) };
   Ok(path.into())
}

/// A new `IShellLinkW` and its `IPersistFile`.
fn new_link() -> misstep::Result<(Com, Com)> {
   let mut raw = ptr::null_mut();
   // SAFETY: COM is initialized on this thread.
   check(
      unsafe {
         CoCreateInstance(
            &SHELL_LINK,
            ptr::null_mut(),
            INPROC_SERVER,
            &ISHELL_LINK_W,
            &raw mut raw,
         )
      },
      "CoCreateInstance",
   )?;
   let link = Com(raw);
   let mut raw = ptr::null_mut();
   // SAFETY: a live `IShellLinkW`.
   check(
      unsafe {
         (link.vtable::<ShellLink>().query_interface)(link.0, &IPERSIST_FILE, &raw mut raw)
      },
      "QueryInterface",
   )?;
   Ok((link, Com(raw)))
}

fn create(
   shortcut: &Path,
   target: &Path,
   args: &str,
   description: &str,
) -> misstep::Result<()> {
   let (link, file) = new_link()?;
   let shell = link.vtable::<ShellLink>();
   let (target, args, description) = (wide(target), wide(args), wide(description));
   // SAFETY: a live `IShellLinkW` and NUL-terminated strings.
   unsafe {
      check((shell.set_path)(link.0, target.as_ptr()), "SetPath")?;
      check((shell.set_arguments)(link.0, args.as_ptr()), "SetArguments")?;
      check(
         (shell.set_description)(link.0, description.as_ptr()),
         "SetDescription",
      )?;
   }
   let shortcut = wide(shortcut);
   // SAFETY: a live `IPersistFile` and a NUL-terminated path.
   check(
      unsafe { (file.vtable::<PersistFile>().save)(file.0, shortcut.as_ptr(), 1) },
      "Save",
   )
}

/// Adds missing HaloCord shortcuts or removes HaloCord-owned links.
pub fn sync(launcher: &Path, legacy: &Path, remove: bool) -> misstep::Result<()> {
   let programs = known_folder(&FOLDER_PROGRAMS)?;
   let desktop = known_folder(&FOLDER_DESKTOP)?;
   let setup = launcher.with_file_name("HaloCordPhoenix-Setup.exe");
   let links = [
      (programs.join("HaloCord.lnk"), launcher, "", "Open HaloCord"),
      (desktop.join("HaloCord.lnk"), launcher, "", "Open HaloCord"),
      (
         programs.join("HaloCord Updates.lnk"),
         setup.as_path(),
         "--check-updates",
         "Check for Stable or Nightly releases",
      ),
   ];
   init_com()?;
   for lnk in [
      programs.join("HaloCord Phoenix.lnk"),
      desktop.join("HaloCord Phoenix.lnk"),
      programs.join("HaloCord Phoenix Updates.lnk"),
      programs.join("HaloCord Phoenix (access gate only).lnk"),
      programs.join("Sunbird.lnk"),
      desktop.join("Sunbird.lnk"),
      programs.join("Sunbird (access gate only).lnk"),
   ] {
      remove_owned(&lnk, &[launcher, &setup, legacy])?;
   }
   for (lnk, target, args, description) in &links {
      if remove {
         remove_owned(lnk, &[*target])?;
      } else if target.is_file() && !lnk.exists() {
         create(lnk, target, args, description)?;
      } else if !remove
         && let Ok(link) = Shortcut::load(lnk)
         && crate::discord::same_path(&link.target, target)
         && !link.icon.as_os_str().is_empty()
         && !link.icon.exists()
      {
         link.set_icon(launcher)?;
         link.save()?;
      }
   }
   Ok(())
}

fn remove_owned(link: &Path, targets: &[&Path]) -> misstep::Result<()> {
   if let Ok(shortcut) = Shortcut::load(link)
      && is_owned_target(&shortcut.target, targets)
   {
      fs::remove_file(link)?;
   }
   Ok(())
}

/// Only shortcuts that actually point at one of our launchers need repair.
pub fn restore(launchers: &[&Path], fallback: Option<&Path>) -> misstep::Result<()> {
   init_com()?;
   let mut result = Ok(());
   for lnk in links()? {
      if let Err(err) = restore_link(&lnk, launchers, fallback) {
         result = Err(err);
      }
   }
   result
}

fn restore_link(link: &Path, launchers: &[&Path], fallback: Option<&Path>) -> misstep::Result<()> {
   let Ok(shortcut) = Shortcut::load(link) else { return Ok(()) };
   if !is_owned_target(&shortcut.target, launchers) {
      return Ok(());
   }
   let original = shortcut.icon.parent().filter(|app| {
      shortcut.icon.is_file() && crate::discord::is_client(app, &shortcut.icon)
   });
   if let Some(target) = original.map(|_| shortcut.icon.as_path()).or(fallback) {
      shortcut.set_target(target)?;
      if !shortcut.icon.is_file() || is_owned_target(&shortcut.icon, launchers) {
         shortcut.set_icon(target)?;
      }
      shortcut.save()?;
   }
   Ok(())
}

fn init_com() -> misstep::Result<()> {
   // SAFETY: the launcher's only thread, which never initializes COM another
   // way. It stays initialized until the process exits, and a second call
   // only counts up.
   check(
      unsafe { CoInitializeEx(ptr::null_mut(), APARTMENT_THREADED) },
      "CoInitializeEx",
   )
}

/// Every shortcut in the Start Menu, on the Desktop and pinned to the taskbar.
fn links() -> misstep::Result<Vec<PathBuf>> {
   let folders = [
      Some(known_folder(&FOLDER_PROGRAMS)?),
      Some(known_folder(&FOLDER_DESKTOP)?),
      known_folder(&FOLDER_USER_PINNED).ok().map(|root| root.join("TaskBar")),
   ];
   Ok(folders
      .iter()
      .flatten()
      .filter_map(|folder| fs::read_dir(folder).ok())
      .flatten()
      .filter_map(Result::ok)
      .map(|entry| entry.path())
      .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lnk")))
      .collect())
}

fn is_owned_target(target: &Path, launchers: &[&Path]) -> bool {
   launchers.iter().any(|launcher| crate::discord::same_path(target, launcher))
}

/// A saved shortcut, loaded with its target and icon file.
struct Shortcut {
   link:   Com,
   file:   Com,
   target: PathBuf,
   icon:   PathBuf,
}

impl Shortcut {
   fn load(path: &Path) -> misstep::Result<Self> {
      let (link, file) = new_link()?;
      let shell = link.vtable::<ShellLink>();
      let path = wide(path);
      // SAFETY: a live `IPersistFile` and a NUL-terminated path; 0 is
      // STGM_READ.
      check(
         unsafe { (file.vtable::<PersistFile>().load)(file.0, path.as_ptr(), 0) },
         "Load",
      )?;
      let mut target = [0u16; MAX_PATH as usize];
      // SAFETY: a live `IShellLinkW` and a buffer of the length passed.
      check(
         unsafe {
            (shell.get_path)(
               link.0,
               target.as_mut_ptr(),
               i32::from(MAX_PATH),
               ptr::null_mut(),
               0,
            )
         },
         "GetPath",
      )?;
      let mut icon = [0u16; MAX_PATH as usize];
      let mut index = 0;
      // SAFETY: a live `IShellLinkW`, a buffer of the length passed and an
      // index slot.
      check(
         unsafe {
            (shell.get_icon)(
               link.0,
               icon.as_mut_ptr(),
               i32::from(MAX_PATH),
               &raw mut index,
            )
         },
         "GetIconLocation",
      )?;
      Ok(Self {
         target: OsString::from_wide(until_nul(&target)).into(),
         icon: OsString::from_wide(until_nul(&icon)).into(),
         link,
         file,
      })
   }

   fn set_target(&self, target: &Path) -> misstep::Result<()> {
      let target = wide(target);
      // SAFETY: a live `IShellLinkW` and a NUL-terminated string.
      check(
         unsafe { (self.link.vtable::<ShellLink>().set_path)(self.link.0, target.as_ptr()) },
         "SetPath",
      )
   }

   fn set_icon(&self, icon: &Path) -> misstep::Result<()> {
      let icon = wide(icon);
      // SAFETY: a live `IShellLinkW` and a NUL-terminated string.
      check(
         unsafe { (self.link.vtable::<ShellLink>().set_icon)(self.link.0, icon.as_ptr(), 0) },
         "SetIconLocation",
      )
   }

   fn save(&self) -> misstep::Result<()> {
      // SAFETY: a live `IPersistFile`; null saves to the file it loaded.
      check(
         unsafe { (self.file.vtable::<PersistFile>().save)(self.file.0, ptr::null(), 1) },
         "Save",
      )
   }
}

fn until_nul(units: &[u16]) -> &[u16] {
   &units[..units.iter().position(|&unit| unit == 0).unwrap_or(units.len())]
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn preserves_ordinary_shortcuts_and_repairs_only_legacy_redirects() {
      let dir = std::env::temp_dir().join(format!("halocord-shortcuts-{}", std::process::id()));
      fs::create_dir_all(&dir).unwrap();
      init_com().unwrap();
      let stock = dir.join("Discord.exe");
      let launcher = dir.join("HaloCordPhoenix.exe");
      fs::write(&stock, "stock executable").unwrap();
      fs::write(&launcher, "old launcher").unwrap();
      let ordinary = dir.join("Discord.lnk");
      let redirected = dir.join("Discord Legacy.lnk");
      create(&ordinary, &stock, "--start-minimized", "Discord", &stock).unwrap();
      create(&redirected, &launcher, "", "Discord", &stock).unwrap();
      let ordinary_before = fs::read(&ordinary).unwrap();
      remove_owned(&ordinary, &[&launcher]).unwrap();
      restore_link(&ordinary, &[&launcher], Some(&stock)).unwrap();
      restore_link(&redirected, &[&launcher], Some(&stock)).unwrap();
      assert_eq!(fs::read(&ordinary).unwrap(), ordinary_before);
      assert!(crate::discord::same_path(&Shortcut::load(&redirected).unwrap().target, &stock));
      fs::remove_dir_all(dir).unwrap();
   }
}
