//! Stereo Loader's native library, loaded by the `hc-stereo-loader` plugin through Sunbird's
//! `native` grant.
//!
//! It carries 99f9's PhoenixStereo hook (`phoenix_stereo_hook.dll`, MIT, from
//! <https://github.com/99f9/PhoenixStereo>) inside itself, writes the hook and its INI beside
//! this library, and loads the hook into Phoenix's process. The hook finds Phoenix's Opus
//! encoder by pattern in `discord_media_core.dll` on every start (never a fixed address) and
//! keeps the microphone's left and right channels apart at 384 kbit/s. It re-reads the INI
//! whenever its modification time changes, so a settings change needs no reload. Its overlay
//! window starts from `ui_enabled` in that INI, which defaults to true in the hook when the
//! file or the line is missing, so this library always writes the INI (with `ui_enabled=false`)
//! before loading the hook: the plugin's settings page is the only control surface.

use std::{
   ffi::{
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
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

/// 99f9's PhoenixStereo hook, built from source by `build-native.ps1` and embedded so the
/// plugin needs to ship only this one library.
const HOOK: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/phoenix_stereo_hook.dll"));
/// The hook's file name beside this library; it reads its INI and writes its log beside itself.
const HOOK_NAME: &str = "phoenix_stereo_hook.dll";
const INI_NAME: &str = "phoenix_stereo.ini";

/// The head of Sunbird's `Api` (version 1), up to the fields this library uses. Sunbird passes a
/// pointer to its full struct; only these leading fields are read.
#[repr(C)]
pub struct Api {
   version: u32,
   context: usize,
   log:     unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
}

type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);

/// An address inside this library, so the module can be found from it.
static ANCHOR: u8 = 0;
static CONTEXT: AtomicUsize = AtomicUsize::new(0);
static LOG: AtomicUsize = AtomicUsize::new(0);
/// The loaded hook, kept for the life of the process.
static HOOKED: AtomicUsize = AtomicUsize::new(0);

/// The settings as the hook's INI takes them: PhoenixStereo's own defaults, with stereo off
/// until the plugin sends its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Config {
   enabled:          bool,
   gain_db:          i16,
   cbr:              bool,
   force_celt:       bool,
   music_signal:     bool,
   fullband:         bool,
   disable_dtx:      bool,
   complexity:       u8,
   lsb_depth:        u8,
   apm_stereo_guard: bool,
   raw_pcm:          bool,
   verbose_stats:    bool,
   ui_enabled:       bool,
   ui_minimized:     bool,
}

impl Default for Config {
   fn default() -> Self {
      Self {
         enabled:          false,
         gain_db:          0,
         cbr:              true,
         force_celt:       true,
         music_signal:     true,
         fullband:         true,
         disable_dtx:      true,
         complexity:       10,
         lsb_depth:        24,
         apm_stereo_guard: true,
         raw_pcm:          false,
         verbose_stats:    false,
         ui_enabled:       false,
         ui_minimized:     true,
      }
   }
}

impl Config {
   /// Takes `key=value` lines, keeping what parses and ignoring the rest.
   fn apply(&mut self, text: &str) {
      for line in text.lines() {
         let line = line.trim();
         if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
         }
         let Some((key, value)) = line.split_once('=') else {
            continue;
         };
         let (key, value) = (key.trim(), value.trim());
         let on = matches!(value, "1" | "true" | "yes" | "on");
         match key {
            "enabled" => self.enabled = on,
            "gain_db" => {
               if let Ok(number) = value.parse::<i16>() {
                  self.gain_db = number.clamp(-12, 30);
               }
            },
            "cbr" => self.cbr = on,
            "force_celt" => self.force_celt = on,
            "music_signal" => self.music_signal = on,
            "fullband" => self.fullband = on,
            "disable_dtx" => self.disable_dtx = on,
            "complexity" => {
               if let Ok(number) = value.parse::<u8>() {
                  self.complexity = number.min(10);
               }
            },
            "lsb_depth" => {
               if let Ok(number) = value.parse::<u8>() {
                  self.lsb_depth = number.clamp(8, 24);
               }
            },
            "apm_stereo_guard" => self.apm_stereo_guard = on,
            "raw_pcm" => self.raw_pcm = on,
            "verbose_stats" => self.verbose_stats = on,
            "ui_enabled" => self.ui_enabled = on,
            "ui_minimized" => self.ui_minimized = on,
            _ => {},
         }
      }
      // The hook's floating overlay window is never shown, whatever the INI lines above said.
      self.ui_enabled = false;
   }

   /// The INI text the hook reads.
   fn to_ini(&self) -> String {
      let flag = |value: bool| if value { "true" } else { "false" };
      format!(
         "enabled={}\ngain_db={}\ncbr={}\nforce_celt={}\nmusic_signal={}\nfullband={}\n\
          disable_dtx={}\ncomplexity={}\nlsb_depth={}\napm_stereo_guard={}\nraw_pcm={}\n\
          verbose_stats={}\nui_enabled={}\nui_minimized={}\n",
         flag(self.enabled),
         self.gain_db,
         flag(self.cbr),
         flag(self.force_celt),
         flag(self.music_signal),
         flag(self.fullband),
         flag(self.disable_dtx),
         self.complexity,
         self.lsb_depth,
         flag(self.apm_stereo_guard),
         flag(self.raw_pcm),
         flag(self.verbose_stats),
         flag(self.ui_enabled),
         flag(self.ui_minimized),
      )
   }
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log(level: u32, text: &str) {
   let (context, log) = (CONTEXT.load(Ordering::Acquire), LOG.load(Ordering::Acquire));
   if log == 0 {
      return;
   }
   // SAFETY: `LOG` holds the `log` function Sunbird passed to `init`, which stays valid while the
   // runtime lives; the text is UTF-8 of `len` bytes.
   unsafe {
      let log: unsafe extern "C" fn(usize, u32, *const u8, usize) = std::mem::transmute(log);
      log(context, level, text.as_ptr(), text.len());
   }
}

#[link(name = "kernel32")]
unsafe extern "system" {
   fn LoadLibraryW(name: *const u16) -> *mut c_void;
   fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
   fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, len: u32) -> u32;
}

/// This library's own folder: where the hook and its INI live.
fn library_dir() -> Option<PathBuf> {
   /// Take the address as the module, and take no reference to give back.
   const FROM_ADDRESS: u32 = 0x4;
   const UNCHANGED_REFCOUNT: u32 = 0x2;
   let mut module: *mut c_void = std::ptr::null_mut();
   // SAFETY: the anchor is inside this loaded library, so the call names this module; the
   // unchanged-reference flag adds nothing to release.
   let found = unsafe {
      GetModuleHandleExW(
         FROM_ADDRESS | UNCHANGED_REFCOUNT,
         (&raw const ANCHOR).cast::<u16>(),
         &raw mut module,
      )
   };
   if found == 0 {
      return None;
   }
   let mut buffer = [0_u16; 1024];
   // SAFETY: `buffer` holds 1024 wide characters.
   let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) };
   if len == 0 || len as usize >= buffer.len() {
      return None;
   }
   let path = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
   path.parent().map(Path::to_path_buf)
}

/// Writes the embedded hook beside this library when it is missing or another build, and
/// returns its path.
fn install_hook(dir: &Path) -> Result<PathBuf, String> {
   let path = dir.join(HOOK_NAME);
   if fs::read(&path).is_ok_and(|bytes| bytes == HOOK) {
      return Ok(path);
   }
   // A loaded hook keeps its file open, so this only replaces an older copy while Discord
   // isn't holding it, which a fresh start never is.
   let temp = dir.join(format!("{HOOK_NAME}.new"));
   fs::write(&temp, HOOK).map_err(|err| format!("{}: {err}", temp.display()))?;
   let _ = fs::remove_file(&path);
   fs::rename(&temp, &path).map_err(|err| format!("{}: {err}", path.display()))?;
   Ok(path)
}

/// Loads the hook once; `None` when it was already loaded.
fn load_hook() -> Result<Option<PathBuf>, String> {
   if HOOKED.load(Ordering::Acquire) != 0 {
      return Ok(None);
   }
   let dir = library_dir().ok_or("this library's folder is unknown")?;
   let path = install_hook(&dir)?;
   let wide = path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
   // SAFETY: `wide` is NUL-terminated, and the file is the hook built from 99f9's source.
   let module = unsafe { LoadLibraryW(wide.as_ptr()) };
   if module.is_null() {
      return Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()));
   }
   HOOKED.store(module as usize, Ordering::Release);
   Ok(Some(path))
}

fn ini_path() -> Result<PathBuf, String> {
   Ok(library_dir().ok_or("this library's folder is unknown")?.join(INI_NAME))
}

/// Writes the settings to the hook's INI, only when they changed, so its mtime check doesn't
/// reload for nothing.
fn write_ini(config: &Config) -> Result<PathBuf, String> {
   let path = ini_path()?;
   let text = config.to_ini();
   if fs::read_to_string(&path).is_ok_and(|old| old == text) {
      return Ok(path);
   }
   let temp = path.with_extension("ini.new");
   fs::write(&temp, &text).map_err(|err| format!("{}: {err}", temp.display()))?;
   fs::rename(&temp, &path).map_err(|err| format!("{}: {err}", path.display()))?;
   Ok(path)
}

/// Sunbird's entry point. Returns 0 on success.
///
/// # Safety
/// `api` points at Sunbird's `Api`, version 1, valid for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   if api.is_null() {
      return 1;
   }
   // SAFETY: Sunbird passes its live `Api`; only the leading fields declared above are read.
   let api = unsafe { &*api };
   if api.version < 1 {
      return 2;
   }
   CONTEXT.store(api.context, Ordering::Release);
   LOG.store(api.log as usize, Ordering::Release);
   // Write the INI before the hook loads: the hook reads it once at init and defaults
   // `ui_enabled` to true when the file or the line is missing, so writing afterwards, on the
   // first settings call, is too late to keep its overlay window closed.
   let initial = lock(&CONFIG).get_or_insert_with(Config::default).clone();
   match write_ini(&initial) {
      Ok(path) => log(2, &format!("stereo: settings written to {} before the hook loads", path.display())),
      Err(err) => log(1, &format!("stereo: settings not written before the hook loads: {err}")),
   }
   match load_hook() {
      Ok(None) => log(2, "stereo: the PhoenixStereo hook was already loaded"),
      Ok(Some(path)) => log(2, &format!("stereo: loaded the PhoenixStereo hook from {}", path.display())),
      Err(err) => log(1, &format!("stereo: the PhoenixStereo hook is not loaded: {err}")),
   }
   0
}

/// Sunbird runs this before taking the library's hooks off: stereo goes back off. The hook stays
/// loaded, since freeing it while a voice thread could be inside is riskier than its off state,
/// which passes everything through untouched.
#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   if let Some(config) = lock(&CONFIG).as_mut() {
      config.enabled = false;
      let _ = write_ini(config);
   }
   log(2, "stereo: off");
}

/// `phoenix.native.call(id, "hc_stereo_set", "enabled=true\ngain_db=6\n...")`: `key=value`
/// lines ([`Config::apply`]) written to the hook's INI. Replies `ok` or why not.
///
/// # Safety
/// `arg` holds `len` readable bytes; `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stereo_set(arg: *const u8, len: usize, reply: Reply, slot: *mut c_void) {
   let text = if arg.is_null() {
      ""
   } else {
      // SAFETY: Sunbird passes `len` readable bytes.
      std::str::from_utf8(unsafe { std::slice::from_raw_parts(arg, len) }).unwrap_or("")
   };
   let answer = {
      let mut config = lock(&CONFIG);
      let config = config.get_or_insert_with(Config::default);
      config.apply(text);
      match write_ini(config) {
         Ok(_) => {
            match load_hook() {
               Ok(None) => log(2, "stereo: settings written; the hook is already loaded"),
               Ok(Some(path)) => log(2, &format!("stereo: settings written; hook loaded from {}", path.display())),
               Err(err) => log(1, &format!("stereo: the hook is not loaded: {err}")),
            }
            "ok".to_owned()
         },
         Err(err) => err,
      }
   };
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

/// `phoenix.native.call(id, "hc_stereo_status", "")`: what is loaded and the settings the hook
/// will read, as JSON.
///
/// # Safety
/// `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stereo_status(
   _arg: *const u8,
   _len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let hooked = HOOKED.load(Ordering::Acquire) != 0;
   let config = lock(&CONFIG);
   let config = config.as_ref().cloned().unwrap_or_default();
   let answer = format!(
      "{{\"hookLoaded\":{hooked},\"ini\":\"{}\",\"settings\":\"{}\"}}",
      ini_path().map(|path| path.display().to_string()).unwrap_or_default(),
      config.to_ini().replace('\n', "\\n"),
   );
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

#[cfg(test)]
mod tests {
   use super::Config;

   #[test]
   fn settings_round_trip_through_the_ini() {
      let mut config = Config::default();
      config.apply("enabled=true\ngain_db=6\ncomplexity=9\nlsb_depth=16\ncbr=false\nraw_pcm=true\nui_enabled=true\n");
      assert!(config.enabled);
      assert!(config.raw_pcm);
      assert_eq!(config.gain_db, 6);
      assert_eq!(config.complexity, 9);
      assert_eq!(config.lsb_depth, 16);
      assert!(!config.cbr);
      // Forced off in `apply`, whatever the lines say: the hook's overlay window never shows.
      assert!(!config.ui_enabled);
      let mut parsed = Config::default();
      parsed.apply(&config.to_ini());
      assert_eq!(parsed, config);
   }

   #[test]
   fn numbers_are_clamped_to_what_opus_takes() {
      let mut config = Config::default();
      config.apply("gain_db=999\ncomplexity=99\nlsb_depth=1\n");
      assert_eq!(config.gain_db, 30);
      assert_eq!(config.complexity, 10);
      assert_eq!(config.lsb_depth, 8);
   }
}
