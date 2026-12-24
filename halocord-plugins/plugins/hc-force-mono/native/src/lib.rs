//! The native library Force Mono and Stereo Guard share, loaded through Sunbird's `native` grant.
//!
//! Discord's voice engine decodes everyone's Opus to interleaved 16 bit stereo inside this
//! process. Three hooks, placed with Sunbird's own hooker, follow a packet there: `receive` knows
//! the user, `insert` sees the packet's bytes, and `decode` turns those bytes into sound. Force
//! Mono averages the two channels after `decode`; Stereo Guard reads how far apart they were.
//!
//! Both plugins ask for what they want every couple of seconds, and it lapses when they stop, so a
//! plugin that goes away leaves nothing behind. Nothing is hooked until one asks.

mod find;
mod levels;

use std::{
   cell::Cell,
   ffi::c_void,
   mem::transmute,
   ptr::null_mut,
   slice::{
      from_raw_parts,
      from_raw_parts_mut,
   },
   sync::{
      LazyLock,
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicPtr,
         AtomicU64,
         Ordering::Relaxed,
      },
   },
   time::Instant,
};

use levels::{
   Levels,
   Source,
   to_mono,
};

/// The head of Sunbird's `Api` (version 1), up to the fields this library uses.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Api {
   version: u32,
   context: usize,
   log:     unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
   hook:    unsafe extern "C" fn(usize, *mut c_void, *mut c_void, *mut *mut c_void) -> i32,
   unhook:  unsafe extern "C" fn(usize, *mut c_void) -> i32,
}

type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);

/// What `decode` fills in: -1 and the samples in each channel when it worked.
#[repr(C)]
struct Decoded {
   status:  i32,
   samples: u64,
}

type Decode =
   unsafe extern "C-unwind" fn(*mut Decoded, *const u8, *const u8, usize, *mut i16, usize, u8) -> *mut Decoded;
type Insert = unsafe extern "C-unwind" fn(usize, u64, *const u8, usize, u64) -> usize;
type Receive = unsafe extern "C-unwind" fn(usize, *const u8, usize, u64, usize, u64, u64, u32, usize) -> usize;

/// Where a decoder keeps its channel count, as a power of two.
const CHANNEL_SHIFT: usize = 0x41;
/// How long a request lasts. The plugins repeat theirs at least every two seconds.
const LEASE_MS: u64 = 6000;

static DECODE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static INSERT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static RECEIVE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static MONO_UNTIL: AtomicU64 = AtomicU64::new(0);
static MEASURE_UNTIL: AtomicU64 = AtomicU64::new(0);
static LEVELS: LazyLock<Mutex<Levels>> = LazyLock::new(Mutex::default);
static HOOKS: Mutex<Hooks> = Mutex::new(Hooks { apis: Vec::new(), targets: None, on: false, told: false });
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

thread_local! {
   /// Who the packet being received on this thread is from.
   static FROM: Cell<Option<Source>> = const { Cell::new(None) };
}

struct Hooks {
   /// One for each plugin that loaded this library, and one more for each reload.
   apis:    Vec<Api>,
   targets: Option<[usize; 3]>,
   on:      bool,
   /// Whether the log already says why the hooks are off.
   told:    bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> u64 {
   // From 1, so a lapsed request is always in the past.
   START.elapsed().as_millis() as u64 + 1
}

fn mono() -> bool {
   now() < MONO_UNTIL.load(Relaxed)
}

fn measuring() -> bool {
   now() < MEASURE_UNTIL.load(Relaxed)
}

/// Discord hands the user over as their id in digits.
unsafe fn user_of(text: *const u8, len: usize) -> Option<u64> {
   if text.is_null() || !(15..=20).contains(&len) {
      return None;
   }
   // SAFETY: the engine passes `len` readable bytes.
   std::str::from_utf8(unsafe { from_raw_parts(text, len) }).ok()?.parse().ok()
}

unsafe extern "C-unwind" fn receive(
   connection: usize,
   user: *const u8,
   user_len: usize,
   header: u64,
   a: usize,
   b: u64,
   c: u64,
   word: u32,
   d: usize,
) -> usize {
   // SAFETY: Sunbird stored the original here before this detour could run.
   let original: Receive = unsafe { transmute(RECEIVE.load(Relaxed)) };
   if measuring() {
      // SAFETY: as the engine called this.
      let user = unsafe { user_of(user, user_len) };
      FROM.set(user.map(|user| Source { user, ids: [header as u32, word] }));
   }
   // SAFETY: the engine's own arguments.
   let result = unsafe { original(connection, user, user_len, header, a, b, c, word, d) };
   FROM.set(None);
   result
}

unsafe extern "C-unwind" fn insert(buffer: usize, header: u64, packet: *const u8, len: usize, time: u64) -> usize {
   // SAFETY: as in `receive`.
   let original: Insert = unsafe { transmute(INSERT.load(Relaxed)) };
   if measuring() && !packet.is_null() && len < 8192 {
      // SAFETY: the engine passes `len` readable bytes.
      lock(&LEVELS).insert(buffer, FROM.get(), unsafe { from_raw_parts(packet, len) });
   }
   // SAFETY: the engine's own arguments.
   unsafe { original(buffer, header, packet, len, time) }
}

unsafe extern "C-unwind" fn decode(
   out: *mut Decoded,
   decoder: *const u8,
   packet: *const u8,
   len: usize,
   pcm: *mut i16,
   room: usize,
   fec: u8,
) -> *mut Decoded {
   // SAFETY: as in `receive`.
   let original: Decode = unsafe { transmute(DECODE.load(Relaxed)) };
   // SAFETY: the engine's own arguments.
   let result = unsafe { original(out, decoder, packet, len, pcm, room, fec) };
   let (mono, measuring) = (mono(), measuring());
   if !(mono || measuring) || result.is_null() || pcm.is_null() {
      return result;
   }
   // SAFETY: the original just filled `result`, and used the decoder's channel count.
   let (done, stereo) = unsafe { (&*result, *decoder.add(CHANNEL_SHIFT) == 1) };
   let filled = usize::try_from(done.samples).ok().and_then(|samples| samples.checked_mul(2));
   let Some(filled) = filled.filter(|filled| done.status == -1 && stereo && (1..=room).contains(filled)) else {
      return result;
   };
   // SAFETY: `pcm` holds `room` samples, of which the original wrote `filled`.
   let pcm = unsafe { from_raw_parts_mut(pcm, filled) };
   if mono {
      to_mono(pcm);
   }
   if measuring {
      // SAFETY: the packet the engine just decoded, or null for a lost one.
      let packet = (!packet.is_null()).then(|| unsafe { from_raw_parts(packet, len) });
      lock(&LEVELS).decode(decoder as usize, packet, pcm, now());
   }
   result
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
   fn GetModuleHandleW(name: *const u16) -> *const u8;
}

/// The voice engine's code in memory. `None` until Discord loads it.
#[cfg(windows)]
fn engine() -> Option<&'static [u8]> {
   let name = "discord_media_core.dll\0".encode_utf16().collect::<Vec<_>>();
   // SAFETY: `name` is NUL-terminated.
   let base = unsafe { GetModuleHandleW(name.as_ptr()) };
   if base.is_null() {
      return None;
   }
   // SAFETY: a loaded module starts with its PE headers, which stay mapped with its code.
   unsafe {
      let word = |at: usize| base.add(at).cast::<u32>().read_unaligned() as usize;
      let half = |at: usize| usize::from(base.add(at).cast::<u16>().read_unaligned());
      let pe = word(0x3C);
      let table = pe + 24 + half(pe + 20);
      (0..half(pe + 6))
         .map(|index| table + index * 40)
         .find(|at| from_raw_parts(base.add(*at), 6) == b".text\0")
         .map(|at| from_raw_parts(base.add(word(at + 12)), word(at + 8)))
   }
}

#[cfg(not(windows))]
fn engine() -> Option<&'static [u8]> {
   None
}

impl Hooks {
   fn log(&self, level: u32, text: &str) {
      if let Some(api) = self.apis.last() {
         // SAFETY: Sunbird's log copies the text.
         unsafe { (api.log)(api.context, level, text.as_ptr(), text.len()) };
      }
   }

   fn targets(&mut self) -> Result<[usize; 3], String> {
      if let Some(targets) = self.targets {
         return Ok(targets);
      }
      let code = engine().ok_or("Discord's voice engine is not loaded yet")?;
      let found = find::find(code)?;
      let targets = [found.decode, found.insert, found.receive].map(|at| code.as_ptr() as usize + at);
      self.targets = Some(targets);
      Ok(targets)
   }

   fn place(&mut self) -> Result<(), String> {
      let targets = self.targets()?;
      let detours: [(*mut c_void, &AtomicPtr<c_void>); 3] = [
         (decode as Decode as *mut c_void, &DECODE),
         (insert as Insert as *mut c_void, &INSERT),
         (receive as Receive as *mut c_void, &RECEIVE),
      ];
      // The plugin still running may have placed some of them before.
      self.remove();
      for (target, (detour, original)) in targets.into_iter().zip(detours) {
         // A plugin that went away can no longer hook, so the newest that still can does.
         // SAFETY: `target` starts with the code `find` looked for, the detour has its signature,
         // and `original` lives as long as this library.
         let placed = self
            .apis
            .iter()
            .rev()
            .any(|api| unsafe { (api.hook)(api.context, target as *mut c_void, detour, original.as_ptr()) } == 0);
         if !placed {
            self.remove();
            return Err("HaloCord could not hook the voice engine".to_owned());
         }
      }
      Ok(())
   }

   fn remove(&self) {
      for target in self.targets.into_iter().flatten() {
         for api in &self.apis {
            // SAFETY: Sunbird ignores a target this plugin has no hook on.
            unsafe { (api.unhook)(api.context, target as *mut c_void) };
         }
      }
   }

   /// Puts the hooks on unless they are. Gives back whether they are on.
   fn ensure(&mut self) -> bool {
      if self.on {
         return true;
      }
      match self.place() {
         Ok(()) => {
            self.on = true;
            self.told = false;
            self.log(2, "incoming voice: hooks on");
         },
         Err(err) if !self.told => {
            self.told = true;
            self.log(1, &format!("incoming voice: {err}"));
         },
         Err(_) => {},
      }
      self.on
   }
}

/// Sunbird's entry point. Returns 0 on success.
///
/// # Safety
/// `api` points at Sunbird's `Api`, valid for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   // SAFETY: Sunbird passes its live `Api`, whose head is declared above.
   let Some(api) = (unsafe { api.as_ref() }) else {
      return 1;
   };
   if api.version < 1 {
      return 2;
   }
   lock(&HOOKS).apis.push(*api);
   0
}

/// Sunbird runs this when either plugin goes, then takes that plugin's hooks off. It doesn't say
/// which one went, so both requests lapse now, and the plugin still running puts back what it
/// needs the next time it asks.
#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   MONO_UNTIL.store(0, Relaxed);
   MEASURE_UNTIL.store(0, Relaxed);
   lock(&HOOKS).on = false;
   lock(&LEVELS).forget();
}

unsafe fn text_of<'a>(arg: *const u8, len: usize) -> &'a str {
   if arg.is_null() {
      return "";
   }
   // SAFETY: Sunbird passes `len` readable bytes.
   std::str::from_utf8(unsafe { from_raw_parts(arg, len) }).unwrap_or_default()
}

/// `1` mixes everyone to mono for the next few seconds, `0` stops. Replies `on`, or `off` when
/// nothing is mixed.
///
/// # Safety
/// `arg` holds `len` readable bytes; `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_voice_mono(arg: *const u8, len: usize, reply: Reply, slot: *mut c_void) {
   // SAFETY: as this function's.
   let wanted = unsafe { text_of(arg, len) } == "1";
   let on = wanted && lock(&HOOKS).ensure();
   MONO_UNTIL.store(if on { now() + LEASE_MS } else { 0 }, Relaxed);
   let answer = if on { "on" } else { "off" };
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

/// Everyone's readings after the time in `arg`, as [`Levels::report`] writes them, under a line
/// `<hooks on> <time now> <packets in> <decoded> <matched>`. An empty `arg` stops measuring.
///
/// # Safety
/// As [`hc_voice_mono`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_voice_levels(arg: *const u8, len: usize, reply: Reply, slot: *mut c_void) {
   // SAFETY: as this function's.
   let since = unsafe { text_of(arg, len) }.parse::<u64>().ok();
   let on = since.is_some() && lock(&HOOKS).ensure();
   MEASURE_UNTIL.store(if on { now() + LEASE_MS } else { 0 }, Relaxed);
   let answer = {
      let mut levels = lock(&LEVELS);
      if !on {
         levels.forget();
      }
      let Levels { inserted, decoded, matched, .. } = *levels;
      format!("{} {} {inserted} {decoded} {matched}{}", u8::from(on), now(), levels.report(since.unwrap_or(u64::MAX)))
   };
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

#[cfg(test)]
mod tests {
   use super::*;

   unsafe extern "C-unwind" fn engine_decode(
      out: *mut Decoded,
      _decoder: *const u8,
      _packet: *const u8,
      _len: usize,
      pcm: *mut i16,
      _room: usize,
      _fec: u8,
   ) -> *mut Decoded {
      unsafe {
         for frame in 0..960 {
            *pcm.add(frame * 2) = 8000;
            *pcm.add(frame * 2 + 1) = 0;
         }
         *out = Decoded { status: -1, samples: 960 };
      }
      out
   }

   unsafe extern "C-unwind" fn engine_insert(_: usize, _: u64, _: *const u8, _: usize, _: u64) -> usize {
      5
   }

   /// Calls `insert` inside, as the engine does.
   unsafe extern "C-unwind" fn engine_receive(
      _: usize,
      _: *const u8,
      _: usize,
      header: u64,
      packet: usize,
      len: u64,
      time: u64,
      _: u32,
      _: usize,
   ) -> usize {
      unsafe { insert(9, header, packet as *const u8, len as usize, time) }
   }

   #[test]
   fn follows_a_packet_from_its_user_to_the_sound() {
      DECODE.store(engine_decode as Decode as *mut c_void, Relaxed);
      INSERT.store(engine_insert as Insert as *mut c_void, Relaxed);
      RECEIVE.store(engine_receive as Receive as *mut c_void, Relaxed);
      let packet = (0..80).collect::<Vec<u8>>();
      let user = b"123456789012345678";
      let play = |shift: u8| {
         let mut decoder = [0_u8; 0x80];
         decoder[CHANNEL_SHIFT] = shift;
         let mut pcm = vec![0_i16; 1920];
         let mut out = Decoded { status: 0, samples: 0 };
         let place = &raw mut out;
         let result =
            unsafe { decode(place, decoder.as_ptr(), packet.as_ptr(), packet.len(), pcm.as_mut_ptr(), 1920, 0) };
         assert_eq!(result, place);
         pcm
      };
      assert_eq!(play(1)[..2], [8000, 0]);

      MEASURE_UNTIL.store(u64::MAX, Relaxed);
      let packed = (111_u64 << 48) | (42 << 32) | 777;
      let taken = unsafe {
         receive(1, user.as_ptr(), user.len(), packed, packet.as_ptr() as usize, packet.len() as u64, 0, 555, 0)
      };
      assert_eq!(taken, 5);
      assert_eq!(FROM.get(), None);
      for _ in 0..3 {
         play(1);
      }
      assert_eq!(lock(&LEVELS).matched, 3);

      MONO_UNTIL.store(u64::MAX, Relaxed);
      assert_eq!(play(1)[..4], [4000; 4]);
      // One channel is left alone.
      assert_eq!(play(0)[..2], [8000, 0]);
      sunbird_native_unload();
      assert_eq!(play(1)[..2], [8000, 0]);
   }

   #[test]
   fn only_an_id_names_a_user() {
      let read = |text: &str| unsafe { user_of(text.as_ptr(), text.len()) };
      assert_eq!(read("123456789012345678"), Some(123_456_789_012_345_678));
      assert_eq!(read("12"), None);
      assert_eq!(read("not a user id, no"), None);
   }
}
