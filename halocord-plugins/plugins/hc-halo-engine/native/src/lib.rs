//! HaloCord Engine's native library, loaded by the `hc-halo-engine` plugin through Sunbird's
//! `native` grant.
//!
//! It finds libopus inside Phoenix's media library ([`locate`]) and hooks two functions through
//! Sunbird's own ShadowHook:
//!
//! - `opus_encode_float`, which every outgoing Opus frame goes through. Phoenix makes its call
//!   encoders in one place (the send codec's setup), either mono with `OPUS_APPLICATION_VOIP`
//!   (2048) or stereo with `OPUS_APPLICATION_AUDIO` (2049); the microphone is the VOIP one, Go
//!   Live's sound the AUDIO one. On the microphone's encoder only, the hook sets the stereo
//!   loader's bit rate (and puts Discord's own back when switched off), and runs HaloAudio's
//!   equalizer, reverb and silence switch ([`dsp`]) on a copy of the frame, which it encodes in
//!   place of Discord's. Neutral settings encode Discord's own frame untouched.
//! - `opus_decode`, which each remote voice's decoder goes through (one decoder per voice, in
//!   Phoenix's jitter buffer). After the decoder writes the frame, MicSpamGuard, Force Mono and
//!   HaloAudio's boost, off switch and pan ([`hearing`]) change it in place. Neutral settings
//!   leave it untouched.
//!
//! "Measure the microphone" logs once a second what the encoder was given. Nothing this library
//! logs names a person or carries anything from Discord's session, and nothing goes to Discord
//! but the encoded voice it was already sending.

pub mod config;
pub mod dsp;
pub mod hearing;
pub mod locate;
pub mod meter;

use std::{
   ffi::c_void,
   fs,
   sync::{
      Mutex,
      MutexGuard,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicI32,
         AtomicPtr,
         AtomicU32,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use crate::{
   config::Config,
   dsp::MicChain,
   hearing::{
      Hearing,
      Voices,
   },
   locate::{
      Found,
      FoundDecoder,
      Image,
      Segment,
   },
   meter::Meter,
};

/// The head of Sunbird's `Api` (version 1), up to the fields this library uses. Sunbird passes a
/// pointer to its full struct; only these leading fields are read.
#[repr(C)]
pub struct Api {
   version: u32,
   context: usize,
   log:     unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
   hook: unsafe extern "C" fn(
      context: usize,
      target: *mut c_void,
      detour: *mut c_void,
      original: *mut *mut c_void,
   ) -> i32,
   unhook:  unsafe extern "C" fn(context: usize, target: *mut c_void) -> i32,
}

type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);
type EncodeFloat = unsafe extern "C" fn(
   st: *mut c_void,
   pcm: *const f32,
   frame_size: i32,
   data: *mut u8,
   max_data_bytes: i32,
) -> i32;
type Decode = unsafe extern "C" fn(
   st: *mut c_void,
   data: *const u8,
   len: i32,
   pcm: *mut i16,
   frame_size: i32,
   decode_fec: i32,
) -> i32;
type EncoderCtl = unsafe extern "C" fn(st: *mut c_void, request: i32, ...) -> i32;

const OPUS_OK: i32 = 0;
const OPUS_INTERNAL_ERROR: i32 = -3;
const OPUS_GET_APPLICATION: i32 = 4001;
const OPUS_SET_BITRATE: i32 = 4002;
const OPUS_GET_BITRATE: i32 = 4003;
/// The microphone's encoder: Phoenix's mono voice encoder. Go Live's sound is 2049.
const OPUS_APPLICATION_VOIP: i32 = 2048;
/// libopus's largest frame: 120 ms at 48 kHz.
const MOST_SAMPLES: i32 = 5760;
const MOST_FRAME: usize = 5760 * 2;

static CONTEXT: AtomicUsize = AtomicUsize::new(0);
static LOG: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static DECODE_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CTL: AtomicUsize = AtomicUsize::new(0);
static CHANNELS_OFFSET: AtomicUsize = AtomicUsize::new(0);
static DECODER_CHANNELS_OFFSET: AtomicUsize = AtomicUsize::new(0);
/// Whether the encoder detour measures and logs. Off until the plugin turns it on.
static MEASURING: AtomicBool = AtomicBool::new(false);
/// Encoder calls seen while measuring, so its settings are read about once a second.
static CALLS: AtomicU32 = AtomicU32::new(0);
/// Threads inside either detour right now, so `unload` can let them leave before Sunbird takes
/// the hooks off.
static INSIDE: AtomicUsize = AtomicUsize::new(0);
/// Bumped by each `init` and `unload`, so an older reporter thread stops.
static GENERATION: AtomicU32 = AtomicU32::new(0);
static METER: Meter = Meter::new();
static LAST_BITRATE: AtomicI32 = AtomicI32::new(0);
static LAST_APPLICATION: AtomicI32 = AtomicI32::new(0);
static LAST_ENCODER: AtomicUsize = AtomicUsize::new(0);
static BYTES_OUT: AtomicU64 = AtomicU64::new(0);
static FOUND: Mutex<Option<(Found, usize)>> = Mutex::new(None);
static FOUND_DECODER: Mutex<Option<FoundDecoder>> = Mutex::new(None);
/// Whether this library's hooks are on, and where, for `hc_engine_release`.
static ENCODE_HOOKED: AtomicBool = AtomicBool::new(false);
static DECODE_HOOKED: AtomicBool = AtomicBool::new(false);
static ENCODE_TARGET: AtomicUsize = AtomicUsize::new(0);
static DECODE_TARGET: AtomicUsize = AtomicUsize::new(0);
static HOOK_CONTEXT: AtomicUsize = AtomicUsize::new(0);
static UNHOOK: AtomicUsize = AtomicUsize::new(0);

/// The settings as the plugin last gave them.
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

/// The stereo loader's bit rate for the microphone, 0 for Discord's own.
static WANT_BITRATE: AtomicI32 = AtomicI32::new(0);
/// Microphone frames sent at the stereo loader's rate, and ones left at Discord's because its
/// request can't be put back exactly (automatic or maximum), since the last report.
static RATE_FRAMES: AtomicU32 = AtomicU32::new(0);
static RATE_SKIPPED: AtomicU32 = AtomicU32::new(0);
static RATE_SKIP_TOLD: AtomicBool = AtomicBool::new(false);

/// HaloAudio's microphone chain and the copy it runs on; built by `hc_engine_set`, run on the
/// encoding thread.
struct Mic {
   chain:   MicChain,
   scratch: Box<[f32; MOST_FRAME]>,
}
static MIC: Mutex<Option<Mic>> = Mutex::new(None);
/// Whether the chain changes anything, so a neutral one never takes the lock.
static MIC_ACTIVE: AtomicBool = AtomicBool::new(false);
static MIC_FRAMES: AtomicU32 = AtomicU32::new(0);

/// Call voices: their settings and each voice's state.
struct Heard {
   settings: Voices,
   hearing:  Hearing,
}
static HEARD: Mutex<Option<Heard>> = Mutex::new(None);
static VOICES_ACTIVE: AtomicBool = AtomicBool::new(false);
static DECODED: AtomicU32 = AtomicU32::new(0);
/// Bit 0: a mono decoder was seen, bit 1: a stereo one.
static DECODER_CHANNELS: AtomicU32 = AtomicU32::new(0);

/// Encoders seen, for one console line each: (encoder, channels << 32 | application, thread name
/// as 16 bytes in two words, whether logged).
struct Seen {
   encoder: AtomicUsize,
   shape:   AtomicU64,
   name:    [AtomicU64; 2],
   logged:  AtomicBool,
}
#[expect(clippy::declare_interior_mutable_const, reason = "only to build the array below")]
const SEEN_EMPTY: Seen = Seen {
   encoder: AtomicUsize::new(0),
   shape:   AtomicU64::new(0),
   name:    [AtomicU64::new(0), AtomicU64::new(0)],
   logged:  AtomicBool::new(true),
};
static SEEN: [Seen; 8] = [SEEN_EMPTY; 8];
static SEEN_NEXT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   /// The last encoder this thread noted, so noting is one compare per frame.
   static NOTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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

/// A steady clock for the guards.
fn now() -> Duration {
   static START: OnceLock<Instant> = OnceLock::new();
   START.get_or_init(Instant::now).elapsed()
}

/// How many bytes at a function's start a hook may rewrite (ShadowHook's jump plus padding).
const ENTRY_REWRITE: usize = 32;

/// One readable mapping of `libdiscord_media_core.so` in this process, from `/proc/self/maps`.
#[derive(Clone, Copy)]
struct Mapping {
   start:    usize,
   end:      usize,
   writable: bool,
   offset:   u64,
   inode:    u64,
   /// The device as `/proc/self/maps` writes it (`major:minor`, hex).
   device:   (u32, u32),
}

/// `major:minor` in hex, as `/proc/self/maps` writes a device.
fn parse_device(text: &str) -> Option<(u32, u32)> {
   let (major, minor) = text.split_once(':')?;
   Some((u32::from_str_radix(major, 16).ok()?, u32::from_str_radix(minor, 16).ok()?))
}

/// The media library's file as Phoenix mapped it: its path, device and inode, from
/// `/proc/self/maps`.
fn media_path() -> Option<(String, (u32, u32), u64)> {
   let maps = fs::read_to_string("/proc/self/maps").ok()?;
   maps.lines().filter(|line| line.ends_with("/libdiscord_media_core.so")).find_map(|line| {
      let mut fields = line.split_whitespace().skip(3);
      let device = parse_device(fields.next()?)?;
      let inode = fields.next()?.parse().ok()?;
      Some((line[line.find('/')?..].to_owned(), device, inode))
   })
}

/// The library file, opened only when it is the very file mapped (an update that replaced it
/// since has another inode), so its bytes are the ones Phoenix runs. The file never changes
/// while Phoenix runs, unlike its code in memory: hooks rewrite function entries and leave
/// their pages writable, which splits the mapping.
fn media_file(maps: &[Mapping]) -> Result<fs::File, String> {
   use std::os::unix::fs::MetadataExt as _;
   let (path, device, inode) = media_path().ok_or("no path in /proc/self/maps")?;
   if maps.iter().any(|mapping| mapping.inode != inode || mapping.device != device) {
      return Err("the library's mappings name two files".to_owned());
   }
   let file = fs::File::open(&path).map_err(|err| format!("{path}: {err}"))?;
   let meta = file.metadata().map_err(|err| format!("{path}: {err}"))?;
   // The inode only: on btrfs `stat` names the subvolume's device and `/proc/self/maps` the
   // filesystem's, so devices never agree there. A same-numbered file reached through a mount
   // made since is caught by the caller, which checks the file's bytes against memory.
   if meta.ino() != inode {
      return Err(format!("{path} was replaced since Phoenix loaded it"));
   }
   Ok(file)
}

/// Reads `len` bytes of `file` at `offset`.
fn read_file(file: &fs::File, offset: u64, len: usize) -> Option<Vec<u8>> {
   use std::os::unix::fs::FileExt as _;
   let mut bytes = vec![0_u8; len];
   file.read_exact_at(&mut bytes, offset).ok()?;
   Some(bytes)
}

fn media_mappings() -> Vec<Mapping> {
   let Ok(maps) = fs::read_to_string("/proc/self/maps") else {
      return Vec::new();
   };
   let mut found = maps
      .lines()
      .filter(|line| line.ends_with("/libdiscord_media_core.so"))
      .filter_map(|line| {
         let mut fields = line.split_whitespace();
         let (start, end) = fields.next()?.split_once('-')?;
         let perms = fields.next()?;
         let offset = u64::from_str_radix(fields.next()?, 16).ok()?;
         let device = parse_device(fields.next()?)?;
         let inode = fields.next()?.parse().ok()?;
         if !perms.starts_with('r') {
            return None;
         }
         Some(Mapping {
            start: usize::from_str_radix(start, 16).ok()?,
            end: usize::from_str_radix(end, 16).ok()?,
            writable: perms.as_bytes().get(1) == Some(&b'w'),
            offset,
            inode,
            device,
         })
      })
      .collect::<Vec<_>>();
   found.sort_unstable_by_key(|mapping| mapping.start);
   found
}

/// How far from `start`, up to `start + len`, the library's readable mappings run without a gap
/// (a hook that patched a code page splits its mapping, often leaving that page writable), and
/// whether any piece within that is writable.
fn contiguous(maps: &[Mapping], start: usize, len: usize) -> Option<(usize, bool)> {
   let limit = start.checked_add(len)?;
   let mut at = maps.iter().position(|mapping| mapping.start <= start && start < mapping.end)?;
   let mut end = maps.get(at)?.end;
   let mut writable = maps.get(at)?.writable;
   while end < limit
      && let Some(next) = maps.get(at + 1).filter(|next| next.start == end)
   {
      end = next.end;
      writable |= next.writable;
      at += 1;
   }
   Some((end, writable))
}

/// Reads `len` bytes of this process's memory at `addr` through `/proc/self/mem`: the kernel
/// copies them, so a hook another library writes meanwhile is never read as a Rust borrow.
fn read_mem(mem: &fs::File, addr: usize, len: usize) -> Option<Vec<u8>> {
   use std::os::unix::fs::FileExt as _;
   let mut bytes = vec![0_u8; len];
   mem.read_exact_at(&mut bytes, u64::try_from(addr).ok()?).ok()?;
   Some(bytes)
}

/// Reads the mapped library's program headers and locates the encoder and the decoder in a copy
/// of its code and read-only data.
fn locate_in_process() -> Result<(Found, Option<FoundDecoder>, usize), String> {
   let maps = media_mappings();
   let base = maps
      .iter()
      .find(|mapping| mapping.offset == 0)
      .map(|mapping| mapping.start)
      .ok_or("libdiscord_media_core.so is not loaded in this process (is Discord's voice engine out of process?)")?;
   let mem = fs::File::open("/proc/self/mem").map_err(|err| format!("/proc/self/mem: {err}"))?;
   let header = read_mem(&mem, base, 64).ok_or("the library's header is not readable")?;
   if header.get(..4) != Some(b"\x7fELF".as_slice()) || header.get(4) != Some(&2) {
      return Err("not a 64-bit ELF image".to_owned());
   }
   let read_u16 = |bytes: &[u8], at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
   let read_u64 = |bytes: &[u8], at: usize| {
      bytes
         .get(at..at + 8)
         .and_then(|b| b.try_into().ok())
         .map(u64::from_le_bytes)
         .and_then(|v| usize::try_from(v).ok())
   };
   let phoff = read_u64(&header, 0x20).ok_or("bad header")?;
   let phentsize = usize::from(read_u16(&header, 0x36).ok_or("bad header")?);
   let phnum = usize::from(read_u16(&header, 0x38).ok_or("bad header")?);
   if phentsize < 56 || phnum > 64 {
      return Err("bad program headers".to_owned());
   }
   let table = read_mem(&mem, base + phoff, phentsize * phnum).ok_or("program headers not readable")?;
   let mut eh_hdr = None;
   // The read-only PT_LOADs: (address, file offset, size, executable, mapped end, any part writable).
   let mut loads: Vec<(usize, u64, usize, bool, usize, bool)> = Vec::new();
   for index in 0..phnum {
      let at = index * phentsize;
      let entry = table.get(at..at + 56).ok_or("bad program headers")?;
      let kind = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
      let flags = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
      let file_offset = u64::try_from(read_u64(entry, 8).ok_or("bad header")?).map_err(|_| "bad header")?;
      let vaddr = read_u64(entry, 16).ok_or("bad header")?;
      let filesz = read_u64(entry, 32).ok_or("bad header")?;
      match kind {
         // PT_GNU_EH_FRAME
         0x6474_e550 => eh_hdr = Some(base + vaddr),
         // PT_LOAD, the read-only and code parts only: other threads write the data ones.
         1 if flags & 2 == 0 => {
            let start = base + vaddr;
            let Some((end, writable)) = contiguous(&maps, start, filesz) else {
               continue;
            };
            loads.push((start, file_offset, filesz, flags & 1 != 0, end, writable));
         },
         _ => {},
      }
   }
   // The read-only parts come from the file when it is the one mapped: there no hook has rewritten
   // a function's first bytes, and a split mapping can't cut a part short. It counts as the one
   // mapped when its inode matches and its header, program headers and every read-only data part
   // (which no hook writes) are byte for byte what is in memory. Memory is the fallback.
   let disk = media_file(&maps).and_then(|file| {
      let same = |offset: u64, addr: usize, len: usize| {
         read_file(&file, offset, len).is_some_and(|bytes| read_mem(&mem, addr, len).is_some_and(|live| live == bytes))
      };
      let header_len = phoff + phentsize * phnum;
      if !same(0, base, header_len) {
         return Err("its header is not the one in memory".to_owned());
      }
      for &(start, offset, size, exec, end, writable) in &loads {
         if !exec && (writable || end - start < size || !same(offset, start, size)) {
            return Err("its read-only data is not the one in memory".to_owned());
         }
      }
      Ok(file)
   });
   if let Err(why) = &disk {
      log(1, &format!("engine: reading the library from memory ({why})"));
   }
   let mut from_disk = 0;
   // (address, a copy of its bytes, executable)
   let mut parts: Vec<(usize, Vec<u8>, bool)> = Vec::new();
   let loads_kept = loads.clone();
   for (start, offset, size, exec, end, writable) in loads {
      // From the file only when mapped from start to end without a gap: every address found in
      // it must be a live one.
      if let Ok(file) = &disk
         && end - start >= size
         && let Some(bytes) = read_file(file, offset, size)
      {
         from_disk += 1;
         parts.push((start, bytes, exec));
         continue;
      }
      // Data that turned writable is left out; code a hook patched is read like the rest.
      if writable && !exec {
         continue;
      }
      let len = size.min(end - start);
      let bytes = read_mem(&mem, start, len).ok_or("the library's code is not readable")?;
      parts.push((start, bytes, exec));
   }
   // Code read from the file must be the code that runs: it may differ from memory only where a
   // hook rewrote a function's first bytes. Anything else (another build at the same path) and
   // every part is read from memory instead, as before.
   if from_disk > 0 {
      let starts = {
         let segments = parts.iter().map(|(start, bytes, exec)| Segment { addr: *start, bytes, exec: *exec }).collect();
         let probe = Image { segments, eh_hdr: eh_hdr.ok_or("no PT_GNU_EH_FRAME")?, read_word: &|_| None };
         locate::function_starts(&probe).unwrap_or_default()
      };
      let same = !starts.is_empty()
         && parts.iter().filter(|(_, _, exec)| *exec).all(|(start, bytes, _)| {
            bytes.chunks(1 << 20).enumerate().all(|(index, chunk)| {
               let at = start + (index << 20);
               read_mem(&mem, at, chunk.len())
                  .is_some_and(|live| locate::differs_only_at_entries(at, chunk, &live, &starts, ENTRY_REWRITE))
            })
         });
      if !same {
         log(1, "engine: reading the library from memory (its code on disk is not the code that runs)");
         from_disk = 0;
         parts.clear();
         for (start, _, size, exec, end, writable) in loads_kept {
            if writable && !exec {
               continue;
            }
            let len = size.min(end - start);
            let bytes = read_mem(&mem, start, len).ok_or("the library's code is not readable")?;
            parts.push((start, bytes, exec));
         }
      }
   }
   log(2, &format!("engine: {from_disk} of {} read-only parts read from the library file", parts.len()));
   let segments = parts
      .iter()
      .map(|(start, bytes, exec)| Segment { addr: *start, bytes, exec: *exec })
      .collect::<Vec<_>>();
   let read_word = |addr: usize| {
      let end = addr.checked_add(8)?;
      maps.iter().find(|mapping| mapping.start <= addr && end <= mapping.end)?;
      addr.is_multiple_of(8).then_some(())?;
      let bytes = read_mem(&mem, addr, 8)?;
      Some(u64::from_le_bytes(bytes.try_into().ok()?))
   };
   let image = Image {
      segments,
      eh_hdr: eh_hdr.ok_or("no PT_GNU_EH_FRAME")?,
      read_word: &read_word,
   };
   let found = locate::locate(&image).map_err(|miss| format!("not found: {miss:?}"))?;
   let decoder = match locate::locate_decoder(&image) {
      Ok(decoder) => Some(decoder),
      Err(miss) => {
         log(1, &format!("engine: Opus decoder not found ({miss:?}); call voices stay as they are"));
         None
      },
   };
   Ok((found, decoder, base))
}

fn ctl() -> Option<EncoderCtl> {
   let ctl = CTL.load(Ordering::Acquire);
   // SAFETY: `CTL` is libopus's `opus_encoder_ctl`, found and checked by `locate`.
   (ctl != 0).then(|| unsafe { std::mem::transmute::<usize, EncoderCtl>(ctl) })
}

/// Reads one opus_int32 setting of `st` on its encoding thread.
unsafe fn get(ctl: EncoderCtl, st: *mut c_void, request: i32) -> Option<i32> {
   let mut value = 0_i32;
   // SAFETY: `st` is the live encoder being encoded with on this thread; the getters write one
   // opus_int32.
   (unsafe { ctl(st, request, &raw mut value) } == OPUS_OK).then_some(value)
}

/// About once a second while measuring, keeps the encoder's bit rate and application for the
/// report.
fn note_settings(bitrate: Option<i32>, application: Option<i32>) {
   if !CALLS.fetch_add(1, Ordering::Relaxed).is_multiple_of(50) {
      return;
   }
   if let Some(value) = bitrate {
      LAST_BITRATE.store(value, Ordering::Relaxed);
   }
   if let Some(value) = application {
      LAST_APPLICATION.store(value, Ordering::Relaxed);
   }
}

/// The calling thread's name, from the kernel, as 16 bytes.
fn thread_name() -> [u8; 16] {
   unsafe extern "C" {
      fn prctl(option: i32, ...) -> i32;
   }
   const PR_GET_NAME: i32 = 16;
   let mut name = [0_u8; 16];
   // SAFETY: PR_GET_NAME writes at most 16 bytes, NUL included, into the buffer given.
   unsafe { prctl(PR_GET_NAME, name.as_mut_ptr()) };
   name
}

/// Notes an encoder once per thread switch, for a console line on its first sight.
fn note_encoder(st: usize, channels: i32, application: i32) {
   if NOTED.get() == st {
      return;
   }
   NOTED.set(st);
   if SEEN.iter().any(|seen| seen.encoder.load(Ordering::Relaxed) == st) {
      return;
   }
   let slot = SEEN_NEXT.fetch_add(1, Ordering::Relaxed) % SEEN.len();
   let Some(seen) = SEEN.get(slot) else {
      return;
   };
   let name = thread_name();
   let word = |half: &[u8]| half.try_into().map(u64::from_le_bytes).unwrap_or(0);
   seen.logged.store(true, Ordering::Release);
   seen.encoder.store(st, Ordering::Relaxed);
   seen.shape.store((u64::from(channels.unsigned_abs()) << 32) | u64::from(application.unsigned_abs()), Ordering::Relaxed);
   seen.name[0].store(word(&name[..8]), Ordering::Relaxed);
   seen.name[1].store(word(&name[8..]), Ordering::Relaxed);
   seen.logged.store(false, Ordering::Release);
}

/// Sets the stereo loader's bit rate on the microphone encoder `st` for the frame about to be
/// encoded, and returns Discord's own request to put back right after it. Between frames the
/// encoder always holds Discord's request, so switching off, unloading or a call ending leave
/// nothing to restore. Discord's request is read back exactly only when it is an explicit rate;
/// an encoder on libopus's automatic or maximum rate is left alone. On the encoding thread, the
/// only one that touches `st`.
unsafe fn override_bitrate(ctl: EncoderCtl, st: *mut c_void, channels: i32) -> Option<i32> {
   let want = WANT_BITRATE.load(Ordering::Relaxed);
   if want == 0 {
      return None;
   }
   // SAFETY: on the encoding thread with the live encoder.
   let current = unsafe { get(ctl, st, OPUS_GET_BITRATE) }?;
   let Some(discords) = config::exact_bitrate(current, channels) else {
      RATE_SKIPPED.fetch_add(1, Ordering::Relaxed);
      return None;
   };
   if discords == want {
      RATE_FRAMES.fetch_add(1, Ordering::Relaxed);
      return None;
   }
   // SAFETY: as above; OPUS_SET_BITRATE takes one opus_int32.
   (unsafe { ctl(st, OPUS_SET_BITRATE, want) } == OPUS_OK).then(|| {
      RATE_FRAMES.fetch_add(1, Ordering::Relaxed);
      discords
   })
}

unsafe extern "C" fn encode_float_detour(
   st: *mut c_void,
   pcm: *const f32,
   frame_size: i32,
   data: *mut u8,
   max_data_bytes: i32,
) -> i32 {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let mut input = pcm;
   let mut held = None;
   // Discord's own bit rate request, to put back once this frame is encoded.
   let mut restore = None;
   if !st.is_null() && !pcm.is_null() && (1..=MOST_SAMPLES).contains(&frame_size) {
      let offset = CHANNELS_OFFSET.load(Ordering::Relaxed);
      let channels = if offset == 0 {
         1
      } else {
         // SAFETY: `offset` is where this build's `opus_encode_float` itself reads the channel
         // count from `st`, a live encoder.
         unsafe { st.cast::<u8>().add(offset).cast::<i32>().read_unaligned() }
      };
      let ctl = ctl();
      // SAFETY: on the encoding thread with the live encoder.
      let application = ctl.and_then(|ctl| unsafe { get(ctl, st, OPUS_GET_APPLICATION) });
      if let Some(application) = application {
         note_encoder(st as usize, channels, application);
      }
      let count = usize::try_from(frame_size * channels).unwrap_or(0);
      let fits = (1..=2).contains(&channels) && count <= MOST_FRAME;
      if MEASURING.load(Ordering::Relaxed) {
         if fits {
            // SAFETY: libopus reads `frame_size * channels` floats from `pcm` for this call too.
            let samples = unsafe { std::slice::from_raw_parts(pcm, count) };
            METER.add(samples, channels.unsigned_abs(), frame_size.unsigned_abs());
            LAST_ENCODER.store(st as usize, Ordering::Relaxed);
         }
         // SAFETY: as above.
         let bitrate = ctl.and_then(|ctl| unsafe { get(ctl, st, OPUS_GET_BITRATE) });
         note_settings(bitrate, application);
      }
      if application == Some(OPUS_APPLICATION_VOIP) {
         if let Some(ctl) = ctl {
            // SAFETY: on the encoding thread with the live encoder.
            restore = unsafe { override_bitrate(ctl, st, channels) }.map(|discords| (ctl, discords));
         }
         if fits && MIC_ACTIVE.load(Ordering::Acquire) {
            let mut mic = lock(&MIC);
            if let Some(state) = mic.as_mut()
               && !state.chain.is_neutral()
               && let Some(copy) = state.scratch.get_mut(..count)
            {
               // SAFETY: libopus reads `frame_size * channels` floats from `pcm` for this call.
               copy.copy_from_slice(unsafe { std::slice::from_raw_parts(pcm, count) });
               state.chain.run(copy, channels.unsigned_abs() as usize);
               input = copy.as_ptr();
               MIC_FRAMES.fetch_add(1, Ordering::Relaxed);
               // Held while the copy is encoded, so it can't change under the encoder.
               held = Some(mic);
            }
         }
      }
   }
   // Loaded right before the call, so as little as possible runs between taking the trampoline
   // and entering it.
   let original = ORIGINAL.load(Ordering::Acquire);
   if original.is_null() {
      drop(held);
      if let Some((ctl, discords)) = restore {
         // SAFETY: as above.
         unsafe { ctl(st, OPUS_SET_BITRATE, discords) };
      }
      INSIDE.fetch_sub(1, Ordering::AcqRel);
      return OPUS_INTERNAL_ERROR; // never reached: the hook installs only with an original
   }
   // SAFETY: `original` is the trampoline ShadowHook wrote for `opus_encode_float`.
   let encode: EncodeFloat = unsafe { std::mem::transmute(original) };
   // SAFETY: Discord's own arguments, the samples either Discord's or a processed copy of the
   // same length, kept alive by `held` until the call returns.
   let written = unsafe { encode(st, input, frame_size, data, max_data_bytes) };
   drop(held);
   if let Some((ctl, discords)) = restore {
      // SAFETY: on the encoding thread with the live encoder; puts back the explicit rate it
      // reported before this frame.
      unsafe { ctl(st, OPUS_SET_BITRATE, discords) };
   }
   if written > 0 && MEASURING.load(Ordering::Relaxed) {
      BYTES_OUT.fetch_add(u64::from(written.unsigned_abs()), Ordering::Relaxed);
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
   written
}

unsafe extern "C" fn decode_detour(
   st: *mut c_void,
   data: *const u8,
   len: i32,
   pcm: *mut i16,
   frame_size: i32,
   decode_fec: i32,
) -> i32 {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let original = DECODE_ORIGINAL.load(Ordering::Acquire);
   if original.is_null() {
      INSIDE.fetch_sub(1, Ordering::AcqRel);
      return OPUS_INTERNAL_ERROR; // never reached: the hook installs only with an original
   }
   // SAFETY: `original` is the trampoline ShadowHook wrote for `opus_decode`.
   let decode: Decode = unsafe { std::mem::transmute(original) };
   // SAFETY: Discord's own arguments, passed through unchanged.
   let samples = unsafe { decode(st, data, len, pcm, frame_size, decode_fec) };
   let active = VOICES_ACTIVE.load(Ordering::Acquire);
   if (active || MEASURING.load(Ordering::Relaxed))
      && samples > 0
      && samples <= frame_size
      && samples <= MOST_SAMPLES
      && !st.is_null()
      && !pcm.is_null()
   {
      let offset = DECODER_CHANNELS_OFFSET.load(Ordering::Relaxed);
      // SAFETY: `offset` is where this build's `opus_decode` itself reads the channel count from
      // `st`, a live decoder.
      let channels = unsafe { st.cast::<u8>().add(offset).cast::<i32>().read_unaligned() };
      if offset != 0 && (1..=2).contains(&channels) {
         DECODED.fetch_add(1, Ordering::Relaxed);
         DECODER_CHANNELS.fetch_or(channels.unsigned_abs(), Ordering::Relaxed);
         if active {
            let count = usize::try_from(samples * channels).unwrap_or(0);
            // SAFETY: the decoder just wrote `samples * channels` 16-bit samples to `pcm`, which
            // Discord sized for `frame_size * channels`.
            let frame = unsafe { std::slice::from_raw_parts_mut(pcm, count) };
            let mut heard = lock(&HEARD);
            if let Some(heard) = heard.as_mut() {
               let Heard { settings, hearing } = heard;
               hearing.frame(settings, st as usize, frame, channels.unsigned_abs() as usize, now());
            }
         }
      }
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
   samples
}

fn report_loop(generation: u32) {
   while GENERATION.load(Ordering::Acquire) == generation {
      std::thread::sleep(Duration::from_secs(1));
      if GENERATION.load(Ordering::Acquire) != generation {
         continue;
      }
      for seen in &SEEN {
         if seen.logged.swap(true, Ordering::AcqRel) {
            continue;
         }
         let shape = seen.shape.load(Ordering::Relaxed);
         let mut name = [0_u8; 16];
         name[..8].copy_from_slice(&seen.name[0].load(Ordering::Relaxed).to_le_bytes());
         name[8..].copy_from_slice(&seen.name[1].load(Ordering::Relaxed).to_le_bytes());
         let name = String::from_utf8_lossy(name.split(|byte| *byte == 0).next().unwrap_or_default()).into_owned();
         #[expect(clippy::cast_possible_truncation, reason = "the low half is the application")]
         let application = shape as u32;
         let kind = match application {
            2048 => "voice: treated as your microphone",
            2049 => "audio: Go Live's sound, left alone",
            _ => "other: left alone",
         };
         log(
            2,
            &format!(
               "engine: encoder seen: {} ch, application {application} ({kind}), thread '{name}'",
               shape >> 32
            ),
         );
      }
      let notices = lock(&HEARD).as_mut().map(|heard| (heard.hearing.notices(), heard.hearing.counts()));
      if let Some((notices, (held, voices))) = notices {
         for notice in notices {
            log(
               2,
               &format!(
                  "engine: {} {} call voice #{} ({held} of {voices} held now)",
                  notice.guard,
                  if notice.held { "holds" } else { "lets go of" },
                  notice.voice
               ),
            );
         }
      }
      let skipped = RATE_SKIPPED.swap(0, Ordering::Relaxed);
      if skipped > 0 && !RATE_SKIP_TOLD.swap(true, Ordering::Relaxed) {
         log(
            1,
            "engine: the microphone encoder is on Discord's automatic or maximum bit rate, which \
             can't be put back exactly, so the stereo loader's rate is left off for it",
         );
      }
      if !MEASURING.load(Ordering::Relaxed) {
         DECODED.store(0, Ordering::Relaxed);
         MIC_FRAMES.store(0, Ordering::Relaxed);
         RATE_FRAMES.store(0, Ordering::Relaxed);
         continue;
      }
      let decoded = DECODED.swap(0, Ordering::Relaxed);
      let mic_frames = MIC_FRAMES.swap(0, Ordering::Relaxed);
      let rate_frames = RATE_FRAMES.swap(0, Ordering::Relaxed);
      let Some(second) = METER.take() else {
         if decoded > 0 {
            log(2, &format!("call voices: {decoded} frames decoded in 1 s, channels mask {}", DECODER_CHANNELS.load(Ordering::Relaxed)));
         }
         continue;
      };
      let bytes = BYTES_OUT.swap(0, Ordering::Relaxed);
      let override_note = match WANT_BITRATE.load(Ordering::Relaxed) {
         0 => "Discord's own; the stereo loader's rate is off".to_owned(),
         want => format!("Discord's own; {rate_frames} frames sent at {want}"),
      };
      log(
         2,
         &format!(
            "mic frames: {} in 1 s, {} samples x {} ch, peak {:.1} dBFS, rms {:.1} dBFS, \
             {} bytes out ({} kbit/s), encoder bit rate {} bit/s ({override_note}), application {}, \
             {mic_frames} frames through HaloAudio; call voices: {decoded} frames decoded, channels mask {}",
            second.frames,
            second.frame_size,
            second.channels,
            second.peak_db,
            second.rms_db,
            bytes,
            bytes * 8 / 1000,
            LAST_BITRATE.load(Ordering::Relaxed),
            LAST_APPLICATION.load(Ordering::Relaxed),
            DECODER_CHANNELS.load(Ordering::Relaxed),
         ),
      );
   }
}

/// The microphone state, made the first time with the scratch copy `fresh` holds.
fn chain_slot<'a>(mic: &'a mut Option<Mic>, fresh: &mut Option<Box<[f32; MOST_FRAME]>>) -> &'a mut Mic {
   if mic.is_none()
      && let Some(scratch) = fresh.take()
   {
      *mic = Some(Mic { chain: MicChain::new(&dsp::MicFx::default()), scratch });
   }
   mic.get_or_insert_with(|| Mic { chain: MicChain::new(&dsp::MicFx::default()), scratch: Box::new([0.0; MOST_FRAME]) })
}

/// Makes the library's state follow `config`. Builds the microphone chain here, off the audio
/// threads, and swaps it in.
fn follow(config: &Config) {
   MEASURING.store(config.measure, Ordering::Relaxed);
   WANT_BITRATE.store(config.bitrate, Ordering::Relaxed);
   let chain = MicChain::new(&config.mic);
   let active = !chain.is_neutral();
   // Allocated here, off the encoding thread, before the lock.
   let mut fresh = Some(Box::new([0.0; MOST_FRAME]));
   let old = {
      let mut mic = lock(&MIC);
      let old = std::mem::replace(&mut chain_slot(&mut mic, &mut fresh).chain, chain);
      MIC_ACTIVE.store(active, Ordering::Release);
      old
   };
   // The old chain's lines are freed here, not on the encoding thread.
   drop(old);
   drop(fresh);
   let voices = config.voices();
   let active = !voices.neutral();
   {
      let mut heard = lock(&HEARD);
      let heard = heard.get_or_insert_with(|| Heard {
         settings: Voices::default(),
         hearing:  Hearing::default(),
      });
      heard.hearing.set(&voices);
      heard.settings = voices;
   }
   VOICES_ACTIVE.store(active, Ordering::Release);
}

/// Whether the process's starting environment (read as a file, so no other thread's `setenv`
/// races it) puts Discord's voice engine out of process: `LIBDISCORD_MEDIA_MODE` is exactly `oop`,
/// the one value Phoenix takes for that (it also knows `in_process` and `linked`, and runs in
/// process on anything else). The first entry counts, as `getenv`'s does. Nothing is kept.
fn out_of_process(environment: &[u8]) -> bool {
   environment
      .split(|byte| *byte == 0)
      .find_map(|entry| entry.strip_prefix(b"LIBDISCORD_MEDIA_MODE="))
      == Some(b"oop".as_slice())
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
   // A reload starts neutral; the plugin sends its settings again.
   let config = Config::default();
   follow(&config);
   *lock(&CONFIG) = Some(config);

   // Out of process, Discord's voice runs in its `discord_media` helper, which these hooks never
   // reach: say so plainly and stay off.
   if out_of_process(&fs::read("/proc/self/environ").unwrap_or_default()) {
      log(
         1,
         "engine: Discord's voice engine runs out of process (LIBDISCORD_MEDIA_MODE=oop); the \
          voice engine's hooks would hear nothing, so they stay off",
      );
      return 0;
   }
   let (found, decoder, base) = match locate_in_process() {
      Ok(found) => found,
      Err(err) => {
         log(1, &format!("engine: Opus encoder {err}; staying off"));
         return 0;
      },
   };
   *lock(&FOUND) = Some((found, base));
   CTL.store(found.encoder_ctl, Ordering::Release);
   CHANNELS_OFFSET.store(found.channels_offset.map_or(0, usize::from), Ordering::Release);
   HOOK_CONTEXT.store(api.context, Ordering::Release);
   UNHOOK.store(api.unhook as usize, Ordering::Release);
   // Each hook stands alone: a function another library holds (ShadowHook takes one hook per
   // function) leaves only that half off.
   let encode_note = if ENCODE_HOOKED.load(Ordering::Acquire) {
      "opus_encode_float already hooked by this library".to_owned()
   } else {
      // SAFETY: `encode_float` starts `opus_encode_float` (checked by `locate`); the detour has
      // its exact signature. Sunbird writes the trampoline straight into `ORIGINAL` before the
      // jump goes live, so the first call through the detour already finds it.
      let status = unsafe {
         (api.hook)(
            api.context,
            found.encode_float as *mut c_void,
            encode_float_detour as *mut c_void,
            ORIGINAL.as_ptr(),
         )
      };
      if status == 0 && !ORIGINAL.load(Ordering::Acquire).is_null() {
         ENCODE_HOOKED.store(true, Ordering::Release);
         ENCODE_TARGET.store(found.encode_float, Ordering::Release);
         format!("hooked opus_encode_float at media+{:#x}", found.encode_float - base)
      } else {
         log(
            1,
            &format!(
               "engine: hooking opus_encode_float failed ({status}): another native library holds \
                it; the microphone's bit rate and HaloAudio wait for Discord's next start"
            ),
         );
         "opus_encode_float not hooked".to_owned()
      }
   };
   let mut decode_note = "opus_decode not hooked".to_owned();
   if let Some(decoder) = decoder {
      DECODER_CHANNELS_OFFSET.store(usize::from(decoder.channels_offset), Ordering::Release);
      *lock(&FOUND_DECODER) = Some(decoder);
      if DECODE_HOOKED.load(Ordering::Acquire) {
         decode_note = "opus_decode already hooked by this library".to_owned();
      } else {
         // SAFETY: `decode` starts `opus_decode` (checked by `locate_decoder`); the detour has
         // its exact signature; as above for the trampoline.
         let status = unsafe {
            (api.hook)(
               api.context,
               decoder.decode as *mut c_void,
               decode_detour as *mut c_void,
               DECODE_ORIGINAL.as_ptr(),
            )
         };
         if status == 0 && !DECODE_ORIGINAL.load(Ordering::Acquire).is_null() {
            DECODE_HOOKED.store(true, Ordering::Release);
            DECODE_TARGET.store(decoder.decode, Ordering::Release);
            decode_note = format!(
               "hooked opus_decode at media+{:#x}, decoder channels at +{:#x}",
               decoder.decode - base,
               decoder.channels_offset
            );
         } else {
            log(
               1,
               &format!(
                  "engine: hooking opus_decode failed ({status}): another native library holds it; \
                   call voices stay as they are until Discord's next start"
               ),
            );
         }
      }
   }
   log(
      2,
      &format!(
         "engine: {encode_note}, opus_encoder_ctl at media+{:#x}, channels at encoder+{}; {decode_note}",
         found.encoder_ctl - base,
         found.channels_offset.map_or_else(|| "?".to_owned(), |offset| format!("{offset:#x}")),
      ),
   );
   // A new generation stops the report thread of an earlier `init` on this image.
   let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
   if std::thread::Builder::new()
      .name("hc-engine-report".to_owned())
      .spawn(move || report_loop(generation))
      .is_err()
   {
      log(1, "engine: no thread for the once-a-second report");
   }
   0
}

/// Sunbird runs this before taking the library's hooks off.
#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   GENERATION.fetch_add(1, Ordering::AcqRel);
   MEASURING.store(false, Ordering::Relaxed);
   MIC_ACTIVE.store(false, Ordering::Release);
   VOICES_ACTIVE.store(false, Ordering::Release);
   // The encoder holds Discord's own bit rate between frames, so there is nothing to put back.
   WANT_BITRATE.store(0, Ordering::Relaxed);
   // Frames already inside a detour leave before Sunbird detaches the hooks. One that enters
   // after this still finds its trampoline: ShadowHook
   // keeps a freed trampoline 15 s before reusing it (`SH_ENTER_DELAY_SEC`). A thread stalled
   // longer than that between taking the trampoline and entering it is the one case left; only
   // the host can close it (keep a detached hook's trampoline for the life of the process).
   wait_outside();
   // Sunbird takes every hook of this library off right after this returns.
   ENCODE_HOOKED.store(false, Ordering::Release);
   DECODE_HOOKED.store(false, Ordering::Release);
}

/// Lets frames already inside a detour leave (a frame is well under a millisecond), waiting at
/// most a second.
fn wait_outside() {
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
}

/// `phoenix.native.call(id, "hc_engine_release", "")`: puts everything back to neutral and takes this library's hooks off, for a library
/// the debug console loaded, which Sunbird never unloads. Use it outside calls only. Replies what
/// came off.
///
/// # Safety
/// `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_engine_release(_arg: *const u8, _len: usize, reply: Reply, slot: *mut c_void) {
   let config = Config::default();
   follow(&config);
   *lock(&CONFIG) = Some(config);
   wait_outside();
   let (context, unhook) = (HOOK_CONTEXT.load(Ordering::Acquire), UNHOOK.load(Ordering::Acquire));
   let mut answer = Vec::new();
   if unhook != 0 {
      // SAFETY: `UNHOOK` is the `unhook` Sunbird passed to `init`, valid while the runtime lives.
      let unhook: unsafe extern "C" fn(usize, *mut c_void) -> i32 = unsafe { std::mem::transmute(unhook) };
      for (name, hooked, target) in [
         ("opus_encode_float", &ENCODE_HOOKED, &ENCODE_TARGET),
         ("opus_decode", &DECODE_HOOKED, &DECODE_TARGET),
      ] {
         let at = target.load(Ordering::Acquire);
         if hooked.load(Ordering::Acquire) && at != 0 {
            // SAFETY: `at` is a function this library hooked under `context`.
            let status = unsafe { unhook(context, at as *mut c_void) };
            if status == 0 {
               hooked.store(false, Ordering::Release);
            }
            answer.push(format!("{name}: {}", if status == 0 { "off" } else { "still on" }));
         }
      }
   }
   let answer = if answer.is_empty() { "nothing hooked".to_owned() } else { answer.join(", ") };
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

/// `phoenix.native.call(id, "hc_engine_set", "measure=1\nbitrate=510000\n...")`: `key=value`
/// lines ([`config`]). Replies `ok` or why not; a bad message changes nothing.
///
/// # Safety
/// `arg` holds `len` readable bytes; `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_engine_set(arg: *const u8, len: usize, reply: Reply, slot: *mut c_void) {
   let text = if arg.is_null() {
      ""
   } else {
      // SAFETY: Sunbird passes `len` readable bytes.
      std::str::from_utf8(unsafe { std::slice::from_raw_parts(arg, len) }).unwrap_or("")
   };
   let answer = {
      let mut config = lock(&CONFIG);
      let config = config.get_or_insert_with(Config::default);
      match config.apply(text) {
         Ok(()) => {
            if text.trim() == "measure=1" {
               METER.take();
               BYTES_OUT.store(0, Ordering::Relaxed);
            }
            follow(config);
            "ok".to_owned()
         },
         Err(err) => err,
      }
   };
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

/// Replies the located addresses (relative to the library) and the switches as JSON.
///
/// # Safety
/// `reply` and `slot` are Sunbird's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_engine_status(
   _arg: *const u8,
   _len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let found = *lock(&FOUND);
   let decoder = *lock(&FOUND_DECODER);
   let hooked = ENCODE_HOOKED.load(Ordering::Acquire);
   let decode_hooked = DECODE_HOOKED.load(Ordering::Acquire);
   let held = lock(&HEARD).as_ref().map_or((0, 0), |heard| heard.hearing.counts());
   let answer = found.map_or_else(
      || format!("{{\"found\":false,\"hooked\":{hooked}}}"),
      |(found, base)| {
         format!(
            "{{\"found\":true,\"hooked\":{hooked},\"encodeFloat\":\"{:#x}\",\"encoderCtl\":\"{:#x}\",\
             \"channelsOffset\":{},\"decodeHooked\":{decode_hooked},\"decode\":\"{}\",\
             \"decoderChannelsOffset\":{},\"measuring\":{},\"lastBitrate\":{},\"lastApplication\":{},\
             \"seenEncoder\":{},\"wantBitrate\":{},\"micActive\":{},\
             \"voicesActive\":{},\"voicesHeld\":{},\"voicesKnown\":{}}}",
            found.encode_float - base,
            found.encoder_ctl - base,
            found.channels_offset.map_or(-1, i32::from),
            decoder.map_or_else(|| "none".to_owned(), |decoder| format!("{:#x}", decoder.decode - base)),
            decoder.map_or(-1, |decoder| i32::from(decoder.channels_offset)),
            MEASURING.load(Ordering::Relaxed),
            LAST_BITRATE.load(Ordering::Relaxed),
            LAST_APPLICATION.load(Ordering::Relaxed),
            LAST_ENCODER.load(Ordering::Relaxed) != 0,
            WANT_BITRATE.load(Ordering::Relaxed),
            MIC_ACTIVE.load(Ordering::Relaxed),
            VOICES_ACTIVE.load(Ordering::Relaxed),
            held.0,
            held.1,
         )
      },
   );
   // SAFETY: Sunbird's reply copies the bytes.
   unsafe { reply(slot, answer.as_ptr(), answer.len()) };
}

#[cfg(test)]
mod tests {
   use super::*;

   fn piece(start: usize, end: usize, writable: bool) -> Mapping {
      Mapping { start, end, writable, offset: 0, inode: 0, device: (0, 0) }
   }

   #[test]
   fn code_split_by_hooks_reads_as_one_run() {
      // As Phoenix's media library looked with two hooked pages: the code split in five.
      let maps = [
         piece(0x1000, 0x2000, false),
         piece(0x2000, 0x5000, false),
         piece(0x5000, 0x6000, true),
         piece(0x6000, 0x9000, false),
         piece(0x9000, 0xa000, false),
         piece(0xb000, 0xc000, true),
      ];
      // The code run from 0x2000 for 0x7000 bytes crosses the patched page.
      assert_eq!(contiguous(&maps, 0x2000, 0x7000), Some((0x9000, true)));
      // The header part stops at its own length and stays read-only.
      assert_eq!(contiguous(&maps, 0x1000, 0x1000), Some((0x2000, false)));
      // A gap ends the run; an address outside every mapping has none.
      assert_eq!(contiguous(&maps, 0x9000, 0x3000), Some((0xa000, false)));
      assert_eq!(contiguous(&maps, 0xa800, 0x10), None);
   }

   #[test]
   fn out_of_process_voice_is_told_apart() {
      assert!(out_of_process(b"HOME=/srv/x\0LIBDISCORD_MEDIA_MODE=oop\0PATH=/bin\0"));
      // Phoenix runs in process on anything but exactly "oop".
      for mode in ["in_process", "linked", "out_of_process", "oop ", "OOP", "oops", ""] {
         let environment = format!("LIBDISCORD_MEDIA_MODE={mode}\0");
         assert!(!out_of_process(environment.as_bytes()), "{mode:?}");
      }
      assert!(!out_of_process(b"HOME=/srv/x\0"));
      // The first entry counts.
      assert!(!out_of_process(b"LIBDISCORD_MEDIA_MODE=linked\0LIBDISCORD_MEDIA_MODE=oop\0"));
   }

   #[test]
   fn memory_reads_through_the_kernel() {
      let code = (0..=255_u8).collect::<Vec<_>>();
      let mem = fs::File::open("/proc/self/mem").expect("own memory");
      assert_eq!(read_mem(&mem, code.as_ptr() as usize, code.len()), Some(code));
      assert_eq!(read_mem(&mem, 8, 8), None, "an unmapped address reads as nothing");
   }

   #[test]
   fn devices_read_as_maps_writes_them() {
      // /proc/self/maps writes `fd:01`.
      assert_eq!(parse_device("fd:01"), Some((0xfd, 1)));
      assert_eq!(parse_device("00:2a"), Some((0, 0x2a)));
      assert_eq!(parse_device("zz"), None);
   }

   #[test]
   fn file_parts_read_at_their_offset() {
      // The locator's code copy comes from the file, where a hook's rewrite never shows.
      let path = std::env::temp_dir().join(format!("hc-engine-read-file-{}", std::process::id()));
      let bytes = (0..=255_u8).cycle().take(4096).collect::<Vec<_>>();
      fs::write(&path, &bytes).expect("temp file");
      let file = fs::File::open(&path).expect("temp file");
      assert_eq!(read_file(&file, 1000, 16).as_deref(), Some(&bytes[1000..1016]));
      assert_eq!(read_file(&file, 4090, 16), None, "a part past the end reads as nothing");
      let _ = fs::remove_file(&path);
   }
}
