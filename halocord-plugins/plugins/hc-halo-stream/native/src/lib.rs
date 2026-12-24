//! StreamEnhancer's native library, loaded by the `hc-halo-stream` plugin through Sunbird's
//! `native` grant.
//!
//! `hc_stream_preview` reads Halo's preview picture (a wasm plugin can't read files) and gives it
//! back as the `data:` URI Discord's preview upload carries ([`preview`]).
//!
//! `hc_stream_engine` finds the engine's video send bit rate limits ([`locate`]), hooks them on its
//! first call, and sets the Go Live cap ([`cap`]). With no cap set the hook passes Discord's values
//! through unchanged; it only reads them. `encoder=1` also lifts the encoder's own most to the cap
//! ([`encoder`]), and `fps=N` streams at N frames a second when Discord asks for its top 60
//! ([`framerate`]); each hooks on first use and passes Discord's values through when off.
//!
//! `hc_stream_picture` folds a colour adjustment into the matrix Phoenix draws Go Live, cameras
//! and its previews with ([`picture`]). `hc_stream_engine camera=probe` only looks at the camera's
//! pixel budget ([`camera`]). `hc_stream_engine codec=server` makes Go Live send the codec
//! Discord's server picked for everyone watching ([`codec`]).

pub mod camera;
pub mod cap;
pub mod codec;
pub mod encoder;
pub mod framerate;
pub mod locate;
pub mod picture;
pub mod preview;
pub mod scan;

use std::{
   ffi::c_void,
   fs,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   path::PathBuf,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicPtr,
         AtomicU32,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   time::Duration,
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

type HookFn = unsafe extern "C" fn(
   context: usize,
   target: *mut c_void,
   detour: *mut c_void,
   original: *mut *mut c_void,
) -> i32;
/// The engine's limits function: writes `{least, start, most}` bit/s through `out` for the video
/// send stream whose state is `state`. Its own code takes `out` in rdi and `state` in rsi and
/// returns nothing in a register, as a C function of this signature does.
type LimitsFn = unsafe extern "C" fn(out: *mut u64, state: *const c_void);

static CONTEXT: AtomicUsize = AtomicUsize::new(0);
static LOG: AtomicUsize = AtomicUsize::new(0);
static HOOK: AtomicUsize = AtomicUsize::new(0);
static UNHOOK: AtomicUsize = AtomicUsize::new(0);

/// The trampoline to the engine's own limits function, written by ShadowHook before the hook goes
/// live and never cleared, so a call that entered just before an unload still finds it.
static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The cap in bit/s, 0 for Discord's own.
static CAP: AtomicU64 = AtomicU64::new(0);
/// Discord's lower default read from its code (3.5 Mbit/s in 2.0.100825).
static SD_DEFAULT: AtomicU64 = AtomicU64::new(u64::MAX);
/// Calls inside the detour right now, so `unload` can let them leave.
static INSIDE: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static LAST_MOST: AtomicU64 = AtomicU64::new(0);
static LAST_RAISED: AtomicU64 = AtomicU64::new(0);
/// What the locator found, with the library's load address, once it ran; and whether the hook is
/// on in this `init`'s session.
/// The limits found, the library's load address and the function's address; or why not.
type Found = Result<(locate::Limits, usize, usize), String>;
static FOUND: Mutex<Option<Found>> = Mutex::new(None);
static HOOKED: Mutex<bool> = Mutex::new(false);

/// The send codec plan ([`codec`]): the connection state and three more register arguments,
/// passed through whole; returns nothing its callers read. Takes no stack or float arguments.
type PlanFn = unsafe extern "C" fn(state: *mut u8, b: u64, c: u64, d: u64);
static PLAN_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the plan follows the server's codec (the flag cleared for it).
static FOLLOW_SERVER: AtomicBool = AtomicBool::new(false);
static PLAN_CALLS: AtomicU64 = AtomicU64::new(0);
static PLAN_CLEARED: AtomicU64 = AtomicU64::new(0);
/// The media library's load address and the plan's address once found and hooked.
static PLAN_HOOKED: Mutex<Option<(usize, usize)>> = Mutex::new(None);
/// The media library builds whose send codec plan was read instruction by instruction: Phoenix
/// 2.0.100825 only. Another build leaves Phoenix's own codec choice.
pub const CODEC_VERIFIED_BUILDS: [&str; 1] = ["ee5a57d0e8bb74d0e193fe72a2bc7c34473eaea6"];

/// The video hooks' targets, as their own code takes and returns (2.0.100825; none takes stack
/// or float arguments):
/// - the layers' function: result pointer, a time, the configs and their count, a flag; returns
///   the result pointer;
/// - the video settings handler: state, message, two words and a flag; returns nothing;
/// - the capture start: result pointer (its return slot), the source, the options; returns the
///   result pointer.
type LayersFn = unsafe extern "C" fn(out: *mut u8, now: u64, configs: *mut u8, count: usize, flag: u32) -> *mut u8;
type HandlerFn = unsafe extern "C" fn(state: *mut u8, message: *mut u8, c: usize, d: usize, flag: u32);
type CaptureFn = unsafe extern "C" fn(out: *mut u8, source: *mut u8, options: *mut u8) -> *mut u8;

/// The encoder's layers hook ([`encoder`]): its trampoline, whether it raises, and what it did.
static LAYERS_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static ENCODER_ON: AtomicBool = AtomicBool::new(false);
static LAYERS_CALLS: AtomicU64 = AtomicU64::new(0);
static LAYERS_RAISED: AtomicU64 = AtomicU64::new(0);
static LAST_LAYER_MOST: AtomicU64 = AtomicU64::new(0);
/// The frame rate hooks ([`framerate`]): their trampolines, the rate (0 for Discord's own), where
/// the message and options keep theirs, and how often each was rewritten.
static HANDLER_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CAPTURE_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static FPS: AtomicU32 = AtomicU32::new(0);
static TAG_OFFSET: AtomicUsize = AtomicUsize::new(0);
static FRAMERATE_OFFSET: AtomicUsize = AtomicUsize::new(0);
static REQUESTED_OFFSET: AtomicUsize = AtomicUsize::new(0);
static QUALITY_REWRITES: AtomicU64 = AtomicU64::new(0);
static CAPTURE_REWRITES: AtomicU64 = AtomicU64::new(0);


/// The media library builds whose video hook targets were read instruction by instruction:
/// Phoenix 2.0.100825. Another build is refused until checked the same way and added here.
pub const VERIFIED_BUILDS: [&str; 1] = ["ee5a57d0e8bb74d0e193fe72a2bc7c34473eaea6"];

/// The app builds (`discord-phoenix` itself) whose picture matrix builder was read instruction by
/// instruction: Phoenix 2.0.100825.
pub const VERIFIED_APP_BUILDS: [&str; 1] = ["d63169eff12bb3b2d558d431230859ba1d5391a4"];

/// The surface uniform function ([`picture`]): the uniform it fills, the renderer's state, the
/// frame's colour description, three more register arguments and two stack slots, and one float
/// (`xmm0`); returns nothing. Every argument is passed through as its code takes it (the three
/// registers whole, though it reads 32 bits of each).
type SurfaceFn =
   unsafe extern "C" fn(out: *mut u8, state: *const u8, colour: *const u8, c: u64, d: u64, e: u64, s1: u64, s2: u64, x: f32);
static PICTURE_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The adjustment drawn now, None for Discord's own picture.
static PICTURE: std::sync::RwLock<Option<picture::Affine>> = std::sync::RwLock::new(None);
/// Whether an adjustment is set, so a frame costs no lock while none is.
static PICTURE_ON: AtomicBool = AtomicBool::new(false);
static PICTURE_CALLS: AtomicU64 = AtomicU64::new(0);
static PICTURE_ADJUSTED: AtomicU64 = AtomicU64::new(0);
static PICTURE_REFUSED: AtomicU64 = AtomicU64::new(0);
/// The app's load address and the surface uniform function's address once found and hooked.
static PICTURE_HOOKED: Mutex<Option<(usize, usize)>> = Mutex::new(None);

/// The camera respec ([`camera`]): `state` and the rest of its registers, passed through whole;
/// returns nothing.
type RespecFn = unsafe extern "C" fn(state: *mut u8, b: u64, c: u64, d: u64, e: u64, f: u64);
static CAMERA_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the check reads the camera's fields; it never writes them.
static CAMERA_PROBE: AtomicBool = AtomicBool::new(false);
static CAMERA_CALLS: AtomicU64 = AtomicU64::new(0);
static CAMERA_SEEN: Mutex<Option<camera::Snapshot>> = Mutex::new(None);
/// The media library's load address and the respec's address once found and hooked.
static CAMERA_HOOKED: Mutex<Option<(usize, usize)>> = Mutex::new(None);

/// What the video hooks found in the file: the library's load address, the layers' function's
/// address, and the frame rate hooks (addresses relative to the load address); each or why not.
#[derive(Clone)]
struct Video {
   base:   usize,
   layers: Result<usize, String>,
   rates:  Result<framerate::Rates, String>,
}
static VIDEO: Mutex<Option<Result<Video, String>>> = Mutex::new(None);
/// The video hooks on in this session: (layers, settings handler, capture start) targets.
#[derive(Default)]
struct VideoHooked {
   layers:  Option<usize>,
   handler: Option<usize>,
   capture: Option<usize>,
}
static VIDEO_HOOKED: Mutex<VideoHooked> = Mutex::new(VideoHooked { layers: None, handler: None, capture: None });

pub(crate) const WARN: u32 = 1;
pub(crate) const INFO: u32 = 2;

pub(crate) fn log(level: u32, text: &str) {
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

/// Sunbird calls this after loading the library. Nothing is hooked here.
///
/// # Safety
///
/// `api` is null or points at Sunbird's `Api`, valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   if api.is_null() {
      return 1;
   }
   // SAFETY: checked non-null; Sunbird keeps it valid for the call.
   let api = unsafe { &*api };
   if api.version < 1 {
      return 1;
   }
   CONTEXT.store(api.context, Ordering::Release);
   LOG.store(api.log as usize, Ordering::Release);
   HOOK.store(api.hook as usize, Ordering::Release);
   UNHOOK.store(api.unhook as usize, Ordering::Release);
   // Sunbird took any earlier session's hooks off; the cap starts off again.
   *HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = false;
   *VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = VideoHooked::default();
   CAP.store(0, Ordering::Release);
   ENCODER_ON.store(false, Ordering::Release);
   FPS.store(0, Ordering::Release);
   *PICTURE_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   set_picture(None);
   CAMERA_PROBE.store(false, Ordering::Release);
   *CAMERA_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   FOLLOW_SERVER.store(false, Ordering::Release);
   *PLAN_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   0
}

/// Sunbird calls this before it unloads or reloads the plugin, then takes the hooks off.
#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   CAP.store(0, Ordering::Release);
   ENCODER_ON.store(false, Ordering::Release);
   FPS.store(0, Ordering::Release);
   set_picture(None);
   CAMERA_PROBE.store(false, Ordering::Release);
   FOLLOW_SERVER.store(false, Ordering::Release);
   // Let calls already inside the detour leave before Sunbird detaches the hook. One that enters
   // later still finds its trampoline: ShadowHook keeps a freed trampoline 15 s before reusing it.
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   *HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = false;
   *VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = VideoHooked::default();
   *PICTURE_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   *CAMERA_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   *PLAN_HOOKED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   LOG.store(0, Ordering::Release);
}

/// Sets the adjustment drawn (None for Discord's own picture).
fn set_picture(adjust: Option<picture::Affine>) {
   let on = adjust.is_some();
   *PICTURE.write().unwrap_or_else(PoisonError::into_inner) = adjust;
   PICTURE_ON.store(on, Ordering::Release);
}

/// The detour on the app's surface uniform function: runs Discord's own, then folds the
/// adjustment into the matrix it wrote.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn picture_detour(
   out: *mut u8,
   state: *const u8,
   colour: *const u8,
   c: u64,
   d: u64,
   e: u64,
   s1: u64,
   s2: u64,
   x: f32,
) {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let original = PICTURE_ORIGINAL.load(Ordering::Acquire);
   if !original.is_null() {
      // SAFETY: the function's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, SurfaceFn>(original)(out, state, colour, c, d, e, s1, s2, x) };
   }
   PICTURE_CALLS.fetch_add(1, Ordering::Relaxed);
   if PICTURE_ON.load(Ordering::Acquire) && !out.is_null() && !original.is_null() {
      // Never wait on the setter from a frame: a frame drawn while it writes keeps Discord's.
      let adjust = PICTURE.try_read().ok().and_then(|guard| *guard);
      if let Some(adjust) = adjust {
         // SAFETY: the function just filled the uniform at `out`, whose matrix is sixteen `f32`s
         // at `picture::MATRIX` (its table copy, checked by `picture::find_in_file`); the caller
         // hands it on only after we return, on this thread.
         unsafe {
            let at = out.add(picture::MATRIX).cast::<f32>();
            let matrix: [f32; 16] = std::array::from_fn(|i| at.add(i).read_unaligned());
            if let Some(folded) = picture::fold(matrix, &adjust) {
               for (i, value) in folded.iter().enumerate() {
                  at.add(i).write_unaligned(*value);
               }
               PICTURE_ADJUSTED.fetch_add(1, Ordering::Relaxed);
            } else {
               PICTURE_REFUSED.fetch_add(1, Ordering::Relaxed);
            }
         }
      }
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
}

/// The app's (`discord-phoenix`'s) own mappings, found by the file `/proc/self/exe` names.
fn app_mappings() -> Result<Vec<Mapping>, String> {
   let exe = fs::read_link("/proc/self/exe").map_err(|err| format!("no /proc/self/exe: {err}"))?;
   let exe = exe.to_string_lossy().into_owned();
   let maps = fs::read_to_string("/proc/self/maps").map_err(|err| format!("no maps: {err}"))?;
   Ok(maps
      .lines()
      .filter(|line| line.ends_with(&format!(" {exe}")))
      .filter_map(|line| {
         let mut fields = line.split_whitespace();
         let (start, end) = fields.next()?.split_once('-')?;
         let perms = fields.next()?;
         let offset = usize::from_str_radix(fields.next()?, 16).ok()?;
         let _device = fields.next()?;
         let inode = fields.next()?.parse().ok()?;
         Some(Mapping {
            start: usize::from_str_radix(start, 16).ok()?,
            end: usize::from_str_radix(end, 16).ok()?,
            exec: perms.as_bytes().get(2) == Some(&b'x'),
            offset,
            inode,
            path: exe.clone(),
         })
      })
      .collect())
}

/// Finds the surface uniform function in the app's file (only on a checked build) and hooks it.
/// The app's load address and the function's address.
fn hook_picture() -> Result<(usize, usize), String> {
   let mut hooked = PICTURE_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(found) = *hooked {
      return Ok(found);
   }
   let mappings = app_mappings()?;
   let base = mappings.iter().find(|map| map.offset == 0).map(|map| map.start).ok_or("the app is not mapped")?;
   let (path, inode) = mappings.first().map(|map| (map.path.clone(), map.inode)).ok_or("no path")?;
   let library = scan::Library::open(std::path::Path::new(&path), inode)?;
   let build = library.build_id();
   if !build.as_deref().is_some_and(|build| VERIFIED_APP_BUILDS.contains(&build)) {
      return Err(format!(
         "Phoenix's app (build {}) is not one this library was checked against",
         build.as_deref().unwrap_or("unknown")
      ));
   }
   let surface = picture::find_in_file(&library)?;
   let target = base
      .checked_add(usize::try_from(surface.function).map_err(|_| "address out of range")?)
      .ok_or("address out of range")?;
   if !in_exec(&mappings, target) {
      return Err("the surface uniform function is not mapped executable".to_owned());
   }
   hook_one(target, picture_detour as *mut c_void, &PICTURE_ORIGINAL)?;
   log(INFO, &format!("stream: hooked the video surface matrix at app+{:#x}", surface.function));
   *hooked = Some((base, target));
   Ok((base, target))
}

/// `off` draws Discord's own picture (and never hooks); `m=` and twelve numbers (rows of three
/// coefficients and an offset, RGB from 0 to 1) draws watched video through that adjustment,
/// hooking on first use; `status` only reads.
fn picture_command(arg: &str) -> String {
   let counts = || {
      format!(
         "\"calls\":{},\"adjusted\":{},\"refused\":{}",
         PICTURE_CALLS.load(Ordering::Relaxed),
         PICTURE_ADJUSTED.load(Ordering::Relaxed),
         PICTURE_REFUSED.load(Ordering::Relaxed)
      )
   };
   let hooked = || PICTURE_HOOKED.lock().unwrap_or_else(PoisonError::into_inner).is_some();
   match arg {
      "off" => {
         set_picture(None);
         format!("{{\"picture\":false,\"hooked\":{},{}}}", hooked(), counts())
      },
      "status" => format!("{{\"picture\":{},\"hooked\":{},{}}}", PICTURE_ON.load(Ordering::Relaxed), hooked(), counts()),
      _ => {
         let Some(adjust) = picture::Affine::parse(arg) else {
            // Never leave an older picture drawn in place of one that was refused.
            set_picture(None);
            return "{\"picture\":false,\"error\":\"expected off, status or m= and twelve numbers\"}".to_owned();
         };
         match hook_picture() {
            Ok((base, target)) => {
               set_picture(Some(adjust));
               format!("{{\"picture\":true,\"hooked\":true,\"function\":\"app+{:#x}\",{}}}", target - base, counts())
            },
            Err(err) => {
               log(WARN, &format!("stream: the picture panel can't draw here ({err}); pictures stay Discord's"));
               format!("{{\"picture\":false,\"hooked\":false,\"why\":{err:?}}}")
            },
         }
      },
   }
}

/// Takes the picture hook off (for a check run from the debug console); Sunbird's status.
fn unhook_picture() -> i32 {
   set_picture(None);
   let mut hooked = PICTURE_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   let Some((_, target)) = *hooked else {
      return 0;
   };
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   let status = unhook_one(target);
   if status == 0 {
      *hooked = None;
   }
   status
}

/// The picture of watched video: see [`picture_command`].
///
/// # Safety
///
/// Sunbird's export contract, as [`hc_stream_preview`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stream_picture(arg: *const u8, len: usize, reply: Option<Reply>, slot: *mut c_void) {
   // SAFETY: forwarded from Sunbird.
   let arg = unsafe { argument(arg, len) }.trim().to_owned();
   let text = catch_unwind(AssertUnwindSafe(|| picture_command(&arg))).unwrap_or_else(|_| "{\"error\":\"panicked\"}".to_owned());
   // SAFETY: forwarded from Sunbird.
   unsafe { answer(reply, slot, text.as_bytes()) };
}

/// Raises each layer's most in the vector at `config` (the layers' function's third argument)
/// to the cap.
///
/// # Safety
///
/// `config` is the vector the encoder setup just made and handed over: `{cap, pointer, length}`
/// at [`encoder::VEC_POINTER`] and [`encoder::VEC_LENGTH`], each layer [`encoder::LAYER_SIZE`]
/// bytes of `u64`s.
unsafe fn raise_layers(config: usize, cap: u64) {
   // SAFETY: as the caller promised.
   let (pointer, length) = unsafe {
      (
         (config as *const u8).add(encoder::VEC_POINTER).cast::<u64>().read_unaligned(),
         (config as *const u8).add(encoder::VEC_LENGTH).cast::<u64>().read_unaligned(),
      )
   };
   if pointer == 0 || length == 0 || length > encoder::MOST_LAYERS {
      return;
   }
   let sd_default = SD_DEFAULT.load(Ordering::Relaxed);
   for index in 0..usize::try_from(length).unwrap_or(0) {
      let layer = (pointer as usize + index * encoder::LAYER_SIZE) as *mut u8;
      // SAFETY: the vector's own layers, `length` of them; the caller hands them to the original
      // only after this returns, on this thread.
      unsafe {
         let read = |at: usize| layer.add(at).cast::<u64>().read_unaligned();
         let (least, start, most) = (read(encoder::LAYER_LEAST), read(encoder::LAYER_START), read(encoder::LAYER_MOST));
         LAST_LAYER_MOST.store(most, Ordering::Relaxed);
         if let Some(raised) = encoder::raised_layer(least, start, most, cap, sd_default) {
            layer.add(encoder::LAYER_MOST).cast::<u64>().write_unaligned(raised);
            LAYERS_RAISED.fetch_add(1, Ordering::Relaxed);
         }
      }
   }
}

/// The detour on the encoder's layers' function: raises the layers' most to the cap, then runs
/// Discord's own. Only for one config, as the encoder setup hands it (`mov ecx, 1`, checked by
/// `encoder`): its function reads the configs only through their count.
unsafe extern "C" fn layers_detour(out: *mut u8, now: u64, configs: *mut u8, count: usize, flag: u32) -> *mut u8 {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   LAYERS_CALLS.fetch_add(1, Ordering::Relaxed);
   let cap = CAP.load(Ordering::Acquire);
   if ENCODER_ON.load(Ordering::Acquire) && cap != 0 && count == 1 && !configs.is_null() {
      // SAFETY: `configs` is the one config the encoder setup just made: the layers' vector (see
      // `encoder`).
      unsafe { raise_layers(configs as usize, cap) };
   }
   let original = LAYERS_ORIGINAL.load(Ordering::Acquire);
   let result = if original.is_null() {
      out // never reached: the hook installs only with an original
   } else {
      // SAFETY: the layers' function's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, LayersFn>(original)(out, now, configs, count, flag) }
   };
   INSIDE.fetch_sub(1, Ordering::AcqRel);
   result
}

/// Rewrites a requested 60 at `at` to the rate set.
///
/// # Safety
///
/// `at` is a `u32` frame rate in a message or options the caller owns on this thread.
unsafe fn rewrite_rate(at: *mut u32, rewrites: &AtomicU64) {
   // SAFETY: as the caller promised.
   let requested = unsafe { at.read_unaligned() };
   if let Some(raised) = framerate::raised(requested, FPS.load(Ordering::Acquire)) {
      // SAFETY: as above.
      unsafe { at.write_unaligned(raised) };
      rewrites.fetch_add(1, Ordering::Relaxed);
   }
}

/// The detour on the video settings handler: the Go Live quality's frame rate, when the message
/// carries one at Discord's top rate, becomes the rate set.
unsafe extern "C" fn handler_detour(state: *mut u8, message: *mut u8, c: usize, d: usize, flag: u32) {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let (tag, rate) = (TAG_OFFSET.load(Ordering::Relaxed), FRAMERATE_OFFSET.load(Ordering::Relaxed));
   if FPS.load(Ordering::Acquire) != 0 && !message.is_null() && tag != 0 && rate != 0 {
      // SAFETY: the handler's message, whose quality option tag and frame rate sit at these
      // offsets (read from the handler's own copy of them by `framerate`).
      unsafe {
         if message.add(tag).cast::<u32>().read_unaligned() == 1 {
            rewrite_rate(message.add(rate).cast(), &QUALITY_REWRITES);
         }
      }
   }
   let original = HANDLER_ORIGINAL.load(Ordering::Acquire);
   if !original.is_null() {
      // SAFETY: the handler's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, HandlerFn>(original)(state, message, c, d, flag) };
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
}

/// The detour on the screen capture start: a requested 60 becomes the rate set, before it offers
/// PipeWire `max(requested, 60)`.
unsafe extern "C" fn capture_detour(out: *mut u8, source: *mut u8, options: *mut u8) -> *mut u8 {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let at = REQUESTED_OFFSET.load(Ordering::Relaxed);
   if FPS.load(Ordering::Acquire) != 0 && !options.is_null() && at != 0 {
      // SAFETY: the capture's options, whose requested frame rate is at `at` (read from the
      // capture start's own copy and offer by `framerate`).
      unsafe { rewrite_rate(options.add(at).cast(), &CAPTURE_REWRITES) };
   }
   let original = CAPTURE_ORIGINAL.load(Ordering::Acquire);
   let result = if original.is_null() {
      out // never reached: the hook installs only with an original
   } else {
      // SAFETY: the capture start's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, CaptureFn>(original)(out, source, options) }
   };
   INSIDE.fetch_sub(1, Ordering::AcqRel);
   result
}

/// The detour on the engine's limits function: runs Discord's own, notes the most it gave, and
/// raises it to the cap when one is set.
///
/// # Safety
///
/// Called only by the engine in place of its limits function, with that function's arguments.
unsafe extern "C" fn limits_detour(out: *mut u64, state: *const c_void) {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   let original = ORIGINAL.load(Ordering::Acquire);
   if !original.is_null() {
      // SAFETY: `ORIGINAL` is ShadowHook's trampoline to the function this detour replaces, which
      // has this signature (see `LimitsFn`); the arguments are the engine's own.
      unsafe {
         let original: LimitsFn = std::mem::transmute(original);
         original(out, state);
      }
      if !out.is_null() {
         // SAFETY: the engine's function just wrote three `u64`s at `out`.
         let most = unsafe { out.add(2).read() };
         CALLS.fetch_add(1, Ordering::Relaxed);
         LAST_MOST.store(most, Ordering::Relaxed);
         let cap = CAP.load(Ordering::Acquire);
         if let Some(raised) = cap::raised(most, cap, SD_DEFAULT.load(Ordering::Relaxed)) {
            // SAFETY: as above; the slot is the engine's own result.
            unsafe { out.add(2).write(raised) };
            LAST_RAISED.store(raised, Ordering::Relaxed);
         }
      }
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
}

/// One line of `/proc/self/maps` for the media library: start, end, permissions, file offset,
/// inode, path.
struct Mapping {
   start:  usize,
   end:    usize,
   exec:   bool,
   offset: usize,
   inode:  u64,
   path:   String,
}

/// `libdiscord_media_core.so`'s mappings in this process.
fn media_mappings() -> Result<Vec<Mapping>, String> {
   let maps = fs::read_to_string("/proc/self/maps").map_err(|err| format!("no maps: {err}"))?;
   Ok(maps
      .lines()
      .filter(|line| line.ends_with("/libdiscord_media_core.so"))
      .filter_map(|line| {
         let mut fields = line.split_whitespace();
         let (start, end) = fields.next()?.split_once('-')?;
         let perms = fields.next()?;
         let offset = usize::from_str_radix(fields.next()?, 16).ok()?;
         let _device = fields.next()?;
         let inode = fields.next()?.parse().ok()?;
         Some(Mapping {
            start: usize::from_str_radix(start, 16).ok()?,
            end: usize::from_str_radix(end, 16).ok()?,
            exec: perms.as_bytes().get(2) == Some(&b'x'),
            offset,
            inode,
            path: line[line.find('/')?..].to_owned(),
         })
      })
      .collect())
}

/// Finds the limits function: in the library's file (whose bytes never change, unlike its code
/// in memory, which hooks rewrite), then its address through the mapping that holds that part of
/// the file. Only a success is kept, so a later call tries again.
fn found() -> Found {
   let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(Ok(found)) = found.as_ref() {
      return Ok(*found);
   }
   let mappings = media_mappings()?;
   let base = mappings
      .iter()
      .find(|map| map.offset == 0)
      .map(|map| map.start)
      .ok_or("libdiscord_media_core.so is not loaded")?;
   let (path, inode) = mappings
      .first()
      .map(|map| (map.path.clone(), map.inode))
      .ok_or("no path")?;
   // The file opened must be the one mapped: an update that replaced it since has another inode.
   let (file_offset, limits) = locate::find_in_file(std::path::Path::new(&path), inode)?;
   let file_offset = usize::try_from(file_offset).map_err(|_| "offset out of range")?;
   let target = mappings
      .iter()
      .find(|map| {
         map.exec
            && map.inode == inode
            && map.offset <= file_offset
            && file_offset < map.offset + (map.end - map.start)
      })
      .map(|map| map.start + (file_offset - map.offset))
      .ok_or("the function's part of the library is not mapped executable")?;
   let result = (limits, base, target);
   *found = Some(Ok(result));
   Ok(result)
}

/// Hooks the limits function if it isn't yet, and answers what was found as JSON.
fn engine(cap_kbps: Option<u64>) -> String {
   // Discord's own cap needs no hook: `cap=0` never installs one, it only lowers a raised cap.
   if cap_kbps == Some(0) && !*HOOKED.lock().unwrap_or_else(PoisonError::into_inner) {
      CAP.store(0, Ordering::Release);
      return "{\"hooked\":false,\"cap\":0}".to_owned();
   }
   let (limits, base, target) = match found() {
      Ok(found) => found,
      Err(err) => return format!("{{\"found\":false,\"why\":{err:?}}}"),
   };
   SD_DEFAULT.store(u64::from(limits.sd_default), Ordering::Relaxed);
   let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if !*hooked {
      let hook = HOOK.load(Ordering::Acquire);
      if hook == 0 {
         return "{\"found\":true,\"hooked\":false,\"why\":\"no init\"}".to_owned();
      }
      // SAFETY: `HOOK` is Sunbird's `hook` from `init`; `target` starts the limits function
      // (every landmark checked by `locate::find`) and the detour has its signature. ShadowHook
      // writes the trampoline into `ORIGINAL` before the jump goes live.
      let status = unsafe {
         let hook: HookFn = std::mem::transmute(hook);
         hook(
            CONTEXT.load(Ordering::Acquire),
            target as *mut c_void,
            limits_detour as *mut c_void,
            ORIGINAL.as_ptr(),
         )
      };
      if status != 0 || ORIGINAL.load(Ordering::Acquire).is_null() {
         log(WARN, &format!("stream: hooking the bit rate limits failed ({status})"));
         return format!("{{\"found\":true,\"hooked\":false,\"why\":\"hook status {status}\"}}");
      }
      *hooked = true;
      log(
         INFO,
         &format!(
            "stream: hooked the video bit rate limits at media+{:#x}; Discord's own most is {} \
             bit/s over 720p or 30 fps, {} otherwise, under a ceiling of {}",
            target - base,
            limits.hd_default,
            limits.sd_default,
            limits.ceiling
         ),
      );
   }
   if let Some(kbps) = cap_kbps {
      CAP.store(cap::cap_from_kbps(kbps), Ordering::Release);
   }
   format!(
      "{{\"found\":true,\"hooked\":true,\"function\":\"media+{:#x}\",\"discordHd\":{},\
       \"discordSd\":{},\"ceiling\":{},\"cap\":{},\"calls\":{},\"lastMost\":{},\"lastRaised\":{}}}",
      target - base,
      limits.hd_default,
      limits.sd_default,
      limits.ceiling,
      CAP.load(Ordering::Acquire),
      CALLS.load(Ordering::Relaxed),
      LAST_MOST.load(Ordering::Relaxed),
      LAST_RAISED.load(Ordering::Relaxed),
   )
}

/// Takes the hook off (for a check run from the debug console, whose hooks Sunbird keeps until it
/// restarts). Calls already inside leave first.
fn unhook() -> String {
   let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if !*hooked {
      return "{\"hooked\":false}".to_owned();
   }
   let Ok((_, _, target)) = found() else {
      return "{\"hooked\":false}".to_owned();
   };
   CAP.store(0, Ordering::Release);
   let unhook = UNHOOK.load(Ordering::Acquire);
   if unhook == 0 {
      return "{\"hooked\":true,\"why\":\"no init\"}".to_owned();
   }
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   // SAFETY: `UNHOOK` is Sunbird's `unhook` from `init`, for the target this library hooked.
   let status = unsafe {
      let unhook: unsafe extern "C" fn(usize, *mut c_void) -> i32 = std::mem::transmute(unhook);
      unhook(CONTEXT.load(Ordering::Acquire), target as *mut c_void)
   };
   if status == 0 {
      *hooked = false;
   }
   format!("{{\"hooked\":{},\"unhookStatus\":{status}}}", status != 0)
}

/// One pointer-sized word of this process's memory, read through the kernel (`/proc/self/mem`),
/// so an unreadable address fails instead of faulting.
fn read_word(addr: usize) -> Option<u64> {
   use std::os::unix::fs::FileExt as _;
   let mem = fs::File::open("/proc/self/mem").ok()?;
   let mut word = [0_u8; 8];
   mem.read_exact_at(&mut word, u64::try_from(addr).ok()?).ok()?;
   Some(u64::from_le_bytes(word))
}

/// Whether `addr` lies in an executable mapping of the media library.
fn in_exec(mappings: &[Mapping], addr: usize) -> bool {
   mappings.iter().any(|map| map.exec && map.start <= addr && addr < map.end)
}

/// Finds the video hooks in the library file once (a found file is kept; a failure tries again).
fn video_found() -> Result<Video, String> {
   let mut cached = VIDEO.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(Ok(video)) = cached.as_ref() {
      return Ok(video.clone());
   }
   let mappings = media_mappings()?;
   let base = mappings
      .iter()
      .find(|map| map.offset == 0)
      .map(|map| map.start)
      .ok_or("libdiscord_media_core.so is not loaded")?;
   let (path, inode) = mappings.first().map(|map| (map.path.clone(), map.inode)).ok_or("no path")?;
   let library = scan::Library::open(std::path::Path::new(&path), inode)?;
   // The shapes find the places; what they mean (a register kept, a field's use, a function's
   // end) was read instruction by instruction only for these builds.
   let build = library.build_id();
   if !build.as_deref().is_some_and(|build| VERIFIED_BUILDS.contains(&build)) {
      let why = format!(
         "Phoenix's media library (build {}) is not one this library was checked against",
         build.as_deref().unwrap_or("unknown")
      );
      log(WARN, &format!("stream: {why}; the encoder ceiling and frame rate hooks stay off until it is"));
      let video = Video { base, layers: Err(why.clone()), rates: Err(why) };
      *cached = Some(Ok(video.clone()));
      return Ok(video);
   }
   let layers = encoder::find_in_file(&library).and_then(|found| {
      let slot = base.checked_add(usize::try_from(found.slot).map_err(|_| "slot out of range")?).ok_or("slot out of range")?;
      let target = read_word(slot)
         .and_then(|target| usize::try_from(target).ok())
         .ok_or("the layers' GOT slot is not readable")?;
      let relative = target.checked_sub(base).ok_or("the layers' function is outside the library")?;
      encoder::check_callee(&library, relative as u64)?;
      if !in_exec(&mappings, target) {
         return Err("the layers' function is not mapped executable".to_owned());
      }
      Ok(target)
   });
   let rates = framerate::find_in_file(&library).and_then(|rates| {
      for addr in [rates.handler, rates.capture] {
         let addr = usize::try_from(addr).ok().and_then(|addr| base.checked_add(addr)).ok_or("address out of range")?;
         if !in_exec(&mappings, addr) {
            return Err("a frame rate hook's function is not mapped executable".to_owned());
         }
      }
      Ok(rates)
   });
   let video = Video { base, layers, rates };
   *cached = Some(Ok(video.clone()));
   Ok(video)
}

/// Hooks `target` with `detour`, the trampoline written into `original`.
fn hook_one(target: usize, detour: *mut c_void, original: &AtomicPtr<c_void>) -> Result<(), String> {
   let hook = HOOK.load(Ordering::Acquire);
   if hook == 0 {
      return Err("no init".to_owned());
   }
   // SAFETY: `HOOK` is Sunbird's `hook` from `init`; each caller passes a target its locator
   // checked and a detour of that target's shape. ShadowHook writes the trampoline into
   // `original` before the jump goes live.
   let status = unsafe {
      let hook: HookFn = std::mem::transmute(hook);
      hook(CONTEXT.load(Ordering::Acquire), target as *mut c_void, detour, original.as_ptr())
   };
   if status != 0 || original.load(Ordering::Acquire).is_null() {
      return Err(format!("hook status {status}"));
   }
   Ok(())
}

/// Takes the hook on `target` off; Sunbird's status (0 is done).
fn unhook_one(target: usize) -> i32 {
   let unhook = UNHOOK.load(Ordering::Acquire);
   if unhook == 0 {
      return -1;
   }
   // SAFETY: `UNHOOK` is Sunbird's `unhook` from `init`, for a target this library hooked.
   unsafe {
      let unhook: unsafe extern "C" fn(usize, *mut c_void) -> i32 = std::mem::transmute(unhook);
      unhook(CONTEXT.load(Ordering::Acquire), target as *mut c_void)
   }
}

/// `encoder=1` lifts the encoder's own most to the cap (hooking on first use), `encoder=0` passes
/// Discord's through. Needs the cap's limits found first, for Discord's lower default.
fn set_encoder(on: bool) -> String {
   if !on {
      ENCODER_ON.store(false, Ordering::Release);
      return format!("{{\"encoder\":false,\"hooked\":{}}}", VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner).layers.is_some());
   }
   let video = match video_found() {
      Ok(video) => video,
      Err(err) => return format!("{{\"encoder\":false,\"found\":false,\"why\":{err:?}}}"),
   };
   let target = match video.layers {
      Ok(target) => target,
      Err(err) => {
         log(WARN, &format!("stream: the encoder's own bit rate ceiling was not found ({err}); it stays Discord's"));
         return format!("{{\"encoder\":false,\"found\":false,\"why\":{err:?}}}");
      },
   };
   let mut hooked = VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if hooked.layers.is_none() {
      if let Err(err) = hook_one(target, layers_detour as *mut c_void, &LAYERS_ORIGINAL) {
         log(WARN, &format!("stream: hooking the encoder's layers failed ({err})"));
         return format!("{{\"encoder\":false,\"found\":true,\"hooked\":false,\"why\":{err:?}}}");
      }
      hooked.layers = Some(target);
      log(INFO, &format!("stream: hooked the encoder's layers at media+{:#x}; their most follows the cap", target - video.base));
   }
   ENCODER_ON.store(true, Ordering::Release);
   format!(
      "{{\"encoder\":true,\"hooked\":true,\"function\":\"media+{:#x}\",\"calls\":{},\"raised\":{},\"lastLayerMost\":{}}}",
      target - video.base,
      LAYERS_CALLS.load(Ordering::Relaxed),
      LAYERS_RAISED.load(Ordering::Relaxed),
      LAST_LAYER_MOST.load(Ordering::Relaxed),
   )
}

/// `fps=N` streams at N frames a second when Discord asks for its top 60 (both hooks on first
/// use, or neither); `fps=0` passes Discord's rate through.
fn set_fps(fps: u32) -> String {
   if fps == 0 {
      FPS.store(0, Ordering::Release);
      return "{\"fps\":0}".to_owned();
   }
   if !(framerate::LEAST_FPS..=framerate::MOST_FPS).contains(&fps) {
      return format!("{{\"error\":\"fps must be 0 or {} to {}\"}}", framerate::LEAST_FPS, framerate::MOST_FPS);
   }
   let video = match video_found() {
      Ok(video) => video,
      Err(err) => return format!("{{\"fps\":0,\"found\":false,\"why\":{err:?}}}"),
   };
   let rates = match video.rates {
      Ok(rates) => rates,
      Err(err) => {
         log(WARN, &format!("stream: the Go Live frame rate hooks were not found ({err}); streams stay at Discord's 60"));
         return format!("{{\"fps\":0,\"found\":false,\"why\":{err:?}}}");
      },
   };
   let capture = video.base + rates.capture as usize;
   let mut hooked = VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if hooked.handler.is_none() || hooked.capture.is_none() {
      let fresh = match ensure_handler(&mut hooked, video.base, &rates) {
         Ok(fresh) => fresh,
         Err(err) => {
            log(WARN, &format!("stream: hooking the video settings failed ({err}); streams stay at Discord's 60"));
            return format!("{{\"fps\":0,\"found\":true,\"hooked\":false,\"why\":{err:?}}}");
         },
      };
      if hooked.capture.is_none() {
         if let Err(err) = hook_one(capture, capture_detour as *mut c_void, &CAPTURE_ORIGINAL) {
            // Neither or both: a stream encoded for more frames than it is given is worse.
            if fresh
               && let Some(handler) = hooked.handler
               && unhook_one(handler) == 0
            {
               hooked.handler = None;
            }
            log(WARN, &format!("stream: hooking the screen capture failed ({err}); streams stay at Discord's 60"));
            return format!("{{\"fps\":0,\"found\":true,\"hooked\":false,\"why\":{err:?}}}");
         }
         hooked.capture = Some(capture);
      }
      log(
         INFO,
         &format!(
            "stream: hooked the Go Live frame rate at media+{:#x} (quality at message+{:#x}) and media+{:#x} \
             (requested at options+{:#x})",
            rates.handler, rates.framerate_offset, rates.capture, rates.requested_offset
         ),
      );
   }
   FPS.store(fps, Ordering::Release);
   format!(
      "{{\"fps\":{fps},\"hooked\":true,\"handler\":\"media+{:#x}\",\"capture\":\"media+{:#x}\",\"qualityRewrites\":{},\"captureRewrites\":{}}}",
      rates.handler,
      rates.capture,
      QUALITY_REWRITES.load(Ordering::Relaxed),
      CAPTURE_REWRITES.load(Ordering::Relaxed),
   )
}

/// Keeps the offsets the handler detour reads and hooks the video settings handler if it isn't
/// yet; whether it was hooked just now.
fn ensure_handler(hooked: &mut VideoHooked, base: usize, rates: &framerate::Rates) -> Result<bool, String> {
   TAG_OFFSET.store(rates.tag_offset as usize, Ordering::Release);
   FRAMERATE_OFFSET.store(rates.framerate_offset as usize, Ordering::Release);
   REQUESTED_OFFSET.store(rates.requested_offset as usize, Ordering::Release);
   if hooked.handler.is_some() {
      return Ok(false);
   }
   let handler = base + rates.handler as usize;
   hook_one(handler, handler_detour as *mut c_void, &HANDLER_ORIGINAL)?;
   hooked.handler = Some(handler);
   log(INFO, &format!("stream: hooked the video settings at media+{:#x}", rates.handler));
   Ok(true)
}

/// The detour on the camera respec: notes the fields its budget comes from (only when the check
/// is on, and only when the function itself reads them), runs Discord's own, then notes the
/// budget it stored. Reads only; changes nothing.
unsafe extern "C" fn camera_detour(state: *mut u8, b: u64, c: u64, d: u64, e: u64, f: u64) {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   CAMERA_CALLS.fetch_add(1, Ordering::Relaxed);
   // SAFETY: `state` is the camera send state the function reads its kind from on entry, always.
   let respecs = CAMERA_PROBE.load(Ordering::Acquire)
      && !state.is_null()
      && unsafe { state.add(camera::field::KIND).cast::<u32>().read_unaligned() } == 2;
   // SAFETY: with the kind 2 the function reads each of these fields of the same state, under the
   // same tests `camera::read` makes before each read.
   let seen = respecs.then(|| unsafe {
      camera::read(
         |at| state.add(at).read(),
         |at| state.add(at).cast::<u32>().read_unaligned(),
      )
   });
   let original = CAMERA_ORIGINAL.load(Ordering::Acquire);
   if !original.is_null() {
      // SAFETY: the respec's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, RespecFn>(original)(state, b, c, d, e, f) };
   }
   if let Some(mut seen) = seen {
      if seen.capture.is_some() {
         // SAFETY: the state the function was just given, still the caller's; past its capture it
         // reads the tag, and the budget only when the tag is 1, then stores both.
         seen.stored = unsafe {
            camera::stored(
               |at| state.add(at).cast::<u32>().read_unaligned(),
               |at| state.add(at).cast::<u64>().read_unaligned(),
            )
         };
      }
      // Never wait from the media engine's thread: a reader holding it keeps the older one.
      if let Ok(mut slot) = CAMERA_SEEN.try_lock() {
         *slot = Some(seen);
      }
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
}

/// Finds the camera respec in the media library's file (only on a checked build) and hooks it.
/// The library's load address and the function's address.
fn hook_camera() -> Result<(usize, usize), String> {
   let mut hooked = CAMERA_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(found) = *hooked {
      return Ok(found);
   }
   let mappings = media_mappings()?;
   let base = mappings.iter().find(|map| map.offset == 0).map(|map| map.start).ok_or("libdiscord_media_core.so is not loaded")?;
   let (path, inode) = mappings.first().map(|map| (map.path.clone(), map.inode)).ok_or("no path")?;
   let library = scan::Library::open(std::path::Path::new(&path), inode)?;
   let build = library.build_id();
   if !build.as_deref().is_some_and(|build| VERIFIED_BUILDS.contains(&build)) {
      return Err(format!(
         "Phoenix's media library (build {}) is not one this library was checked against",
         build.as_deref().unwrap_or("unknown")
      ));
   }
   let respec = camera::find_in_file(&library)?;
   let target = base
      .checked_add(usize::try_from(respec.function).map_err(|_| "address out of range")?)
      .ok_or("address out of range")?;
   if !in_exec(&mappings, target) {
      return Err("the camera respec is not mapped executable".to_owned());
   }
   hook_one(target, camera_detour as *mut c_void, &CAMERA_ORIGINAL)?;
   log(INFO, &format!("stream: camera check on the respec at media+{:#x} (reads only)", respec.function));
   *hooked = Some((base, target));
   Ok((base, target))
}

/// `camera=probe` hooks the respec (once) and reads the camera's budget fields on each call;
/// `camera=off` stops reading (the hook stays, passing through); `camera` answers what was seen.
fn camera_command(arg: &str) -> String {
   let status = |probe: bool| {
      let hooked = CAMERA_HOOKED.lock().unwrap_or_else(PoisonError::into_inner).map(|(base, target)| target - base);
      let seen = CAMERA_SEEN.lock().unwrap_or_else(PoisonError::into_inner).map_or_else(|| "null".to_owned(), |seen| seen.json());
      format!(
         "{{\"camera\":{probe},\"hooked\":{},\"function\":{},\"calls\":{},\"seen\":{seen}}}",
         hooked.is_some(),
         hooked.map_or_else(|| "null".to_owned(), |at| format!("\"media+{at:#x}\"")),
         CAMERA_CALLS.load(Ordering::Relaxed),
      )
   };
   match arg {
      "off" => {
         CAMERA_PROBE.store(false, Ordering::Release);
         status(false)
      },
      "probe" => match hook_camera() {
         Ok(_) => {
            CAMERA_PROBE.store(true, Ordering::Release);
            status(true)
         },
         Err(err) => {
            log(WARN, &format!("stream: the camera check can't run here ({err})"));
            format!("{{\"camera\":false,\"hooked\":false,\"why\":{err:?}}}")
         },
      },
      _ => status(CAMERA_PROBE.load(Ordering::Relaxed)),
   }
}

/// Takes the camera hook off (for a check run from the debug console); Sunbird's status.
fn unhook_camera() -> i32 {
   CAMERA_PROBE.store(false, Ordering::Release);
   let mut hooked = CAMERA_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   let Some((_, target)) = *hooked else {
      return 0;
   };
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   let status = unhook_one(target);
   if status == 0 {
      *hooked = None;
   }
   status
}

/// The detour on the send codec plan: runs Discord's own with the viewers' codec flag cleared
/// while following the server, and puts the flag back after.
unsafe extern "C" fn plan_detour(state: *mut u8, b: u64, c: u64, d: u64) {
   INSIDE.fetch_add(1, Ordering::AcqRel);
   PLAN_CALLS.fetch_add(1, Ordering::Relaxed);
   let original = PLAN_ORIGINAL.load(Ordering::Acquire);
   let mut restore = None;
   if !state.is_null() && !original.is_null() {
      // SAFETY: `state` is the connection state the plan takes in rdi (checked by
      // `codec::find_in_file`: its own code reads this byte as the flag); the plan and the code
      // that writes the flag run on the media control thread, which is this one.
      unsafe {
         let flag = state.add(codec::FLAG);
         let was = flag.read_volatile();
         if let Some(clear) = codec::cleared(was, FOLLOW_SERVER.load(Ordering::Acquire)) {
            flag.write_volatile(clear);
            restore = Some((flag, was, clear));
            PLAN_CLEARED.fetch_add(1, Ordering::Relaxed);
         }
      }
   }
   if !original.is_null() {
      // SAFETY: the plan's trampoline, of its signature, with its own arguments.
      unsafe { std::mem::transmute::<*mut c_void, PlanFn>(original)(state, b, c, d) };
   }
   if let Some((flag, was, clear)) = restore {
      // SAFETY: as above; the plan never writes the flag, so a value other than ours is someone
      // else's and stays.
      unsafe {
         if flag.read_volatile() == clear {
            flag.write_volatile(was);
         }
      }
   }
   INSIDE.fetch_sub(1, Ordering::AcqRel);
}

/// Finds the send codec plan in the media library's file (only on a checked build) and hooks it.
/// The library's load address and the plan's address.
fn hook_plan() -> Result<(usize, usize), String> {
   let mut hooked = PLAN_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(found) = *hooked {
      return Ok(found);
   }
   let mappings = media_mappings()?;
   let base = mappings.iter().find(|map| map.offset == 0).map(|map| map.start).ok_or("libdiscord_media_core.so is not loaded")?;
   let (path, inode) = mappings.first().map(|map| (map.path.clone(), map.inode)).ok_or("no path")?;
   let library = scan::Library::open(std::path::Path::new(&path), inode)?;
   let build = library.build_id();
   if !build.as_deref().is_some_and(|build| CODEC_VERIFIED_BUILDS.contains(&build)) {
      return Err(format!(
         "Phoenix's media library (build {}) is not one the codec choice was checked against",
         build.as_deref().unwrap_or("unknown")
      ));
   }
   let plan = codec::find_in_file(&library)?;
   let target = base
      .checked_add(usize::try_from(plan.function).map_err(|_| "address out of range")?)
      .ok_or("address out of range")?;
   if !in_exec(&mappings, target) {
      return Err("the send codec plan is not mapped executable".to_owned());
   }
   hook_one(target, plan_detour as *mut c_void, &PLAN_ORIGINAL)?;
   log(
      INFO,
      &format!(
         "stream: hooked the send codec plan at media+{:#x}; Go Live sends the codec Discord's server \
          picks for everyone watching",
         plan.function
      ),
   );
   *hooked = Some((base, target));
   Ok((base, target))
}

/// `codec=server` sends the codec Discord's server picked for everyone watching (hooking the plan
/// on first use); `codec=phoenix` leaves Phoenix's own pick (never hooks; a hook already on
/// passes through); `codec` answers what is set.
fn codec_command(arg: &str) -> String {
   let status = |follow: bool| {
      let hooked = PLAN_HOOKED.lock().unwrap_or_else(PoisonError::into_inner).map(|(base, target)| target - base);
      format!(
         "{{\"codec\":\"{}\",\"hooked\":{},\"function\":{},\"calls\":{},\"cleared\":{}}}",
         if follow { "server" } else { "phoenix" },
         hooked.is_some(),
         hooked.map_or_else(|| "null".to_owned(), |at| format!("\"media+{at:#x}\"")),
         PLAN_CALLS.load(Ordering::Relaxed),
         PLAN_CLEARED.load(Ordering::Relaxed),
      )
   };
   match arg {
      "phoenix" => {
         FOLLOW_SERVER.store(false, Ordering::Release);
         status(false)
      },
      "server" => match hook_plan() {
         Ok(_) => {
            FOLLOW_SERVER.store(true, Ordering::Release);
            status(true)
         },
         Err(err) => {
            log(WARN, &format!("stream: the stream video format can't follow the server here ({err}); Phoenix picks"));
            format!("{{\"codec\":\"phoenix\",\"hooked\":false,\"why\":{err:?}}}")
         },
      },
      _ => status(FOLLOW_SERVER.load(Ordering::Relaxed)),
   }
}

/// Takes the plan's hook off (for a check run from the debug console); Sunbird's status.
fn unhook_plan() -> i32 {
   FOLLOW_SERVER.store(false, Ordering::Release);
   let mut hooked = PLAN_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   let Some((_, target)) = *hooked else {
      return 0;
   };
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   let status = unhook_one(target);
   if status == 0 {
      *hooked = None;
   }
   status
}

/// Takes the video hooks off (with the limits hook, for a check run from the debug console).
fn unhook_video() -> String {
   ENCODER_ON.store(false, Ordering::Release);
   FPS.store(0, Ordering::Release);
   for _ in 0..1000 {
      if INSIDE.load(Ordering::Acquire) == 0 {
         break;
      }
      std::thread::sleep(Duration::from_millis(1));
   }
   let mut guard = VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
   let hooked = &mut *guard;
   let mut statuses = Vec::new();
   for (name, slot) in [("layers", &mut hooked.layers), ("handler", &mut hooked.handler), ("capture", &mut hooked.capture)] {
      if let Some(target) = *slot {
         let status = unhook_one(target);
         if status == 0 {
            *slot = None;
         }
         statuses.push(format!("\"{name}\":{status}"));
      }
   }
   format!("{{{}}}", statuses.join(","))
}

/// `cap=KBPS` sets the Go Live cap (0 for Discord's own), `status` only reads; either hooks the
/// limits on first use. `encoder=0|1` and `fps=N` set the encoder's ceiling and the frame rate
/// ([`set_encoder`], [`set_fps`]); `video` reads them. `camera=probe|off` and `camera` run and
/// read the camera check ([`camera_command`]). `codec=server|phoenix` and `codec` set and read
/// which codec Go Live sends ([`codec_command`]). `unhook` takes every hook off. Answers JSON:
/// what was found, Discord's own values read from its code, the cap, and the last most a stream
/// was given.
///
/// # Safety
///
/// Sunbird's export contract, as [`hc_stream_preview`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stream_engine(
   arg: *const u8,
   len: usize,
   reply: Option<Reply>,
   slot: *mut c_void,
) {
   // SAFETY: forwarded from Sunbird.
   let arg = unsafe { argument(arg, len) }.trim().to_owned();
   let text = catch_unwind(AssertUnwindSafe(|| {
      if arg == "status" {
         engine(None)
      } else if arg == "unhook" {
         let video = unhook_video();
         format!(
            "{{\"limits\":{},\"video\":{video},\"picture\":{},\"camera\":{},\"codec\":{}}}",
            unhook(),
            unhook_picture(),
            unhook_camera(),
            unhook_plan()
         )
      } else if let Some(kbps) = arg.strip_prefix("cap=").and_then(|v| v.parse::<u64>().ok()) {
         engine(Some(kbps))
      } else if let Some(on) = arg.strip_prefix("encoder=").filter(|v| *v == "0" || *v == "1") {
         set_encoder(on == "1")
      } else if let Some(fps) = arg.strip_prefix("fps=").and_then(|v| v.parse::<u32>().ok()) {
         set_fps(fps)
      } else if arg == "camera" {
         camera_command("status")
      } else if let Some(what) = arg.strip_prefix("camera=").filter(|v| *v == "probe" || *v == "off") {
         camera_command(what)
      } else if arg == "codec" {
         codec_command("status")
      } else if let Some(what) = arg.strip_prefix("codec=").filter(|v| *v == "server" || *v == "phoenix") {
         codec_command(what)
      } else if arg == "video" {
         let hooked = VIDEO_HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
         format!(
            "{{\"encoder\":{},\"layersHooked\":{},\"layersCalls\":{},\"layersRaised\":{},\"lastLayerMost\":{},\
             \"fps\":{},\"handlerHooked\":{},\"captureHooked\":{},\"qualityRewrites\":{},\"captureRewrites\":{}}}",
            ENCODER_ON.load(Ordering::Relaxed),
            hooked.layers.is_some(),
            LAYERS_CALLS.load(Ordering::Relaxed),
            LAYERS_RAISED.load(Ordering::Relaxed),
            LAST_LAYER_MOST.load(Ordering::Relaxed),
            FPS.load(Ordering::Relaxed),
            hooked.handler.is_some(),
            hooked.capture.is_some(),
            QUALITY_REWRITES.load(Ordering::Relaxed),
            CAPTURE_REWRITES.load(Ordering::Relaxed),
         )
      } else {
         "{\"error\":\"expected status, video, camera, codec, unhook, cap=KBPS, encoder=0|1, fps=N, camera=probe|off or codec=server|phoenix\"}".to_owned()
      }
   }))
   .unwrap_or_else(|_| "{\"error\":\"panicked\"}".to_owned());
   // SAFETY: forwarded from Sunbird.
   unsafe { answer(reply, slot, text.as_bytes()) };
}

/// Hands `bytes` to Sunbird's `reply`.
///
/// # Safety
///
/// `reply` and `slot` are what Sunbird passed to the export being answered.
unsafe fn answer(reply: Option<Reply>, slot: *mut c_void, bytes: &[u8]) {
   if let Some(reply) = reply {
      // SAFETY: Sunbird's reply copies `len` bytes from `bytes` into `slot`.
      unsafe { reply(slot, bytes.as_ptr(), bytes.len()) };
   }
}

/// The argument Sunbird passed, as text.
///
/// # Safety
///
/// `arg` is null or points at `len` readable bytes.
unsafe fn argument<'a>(arg: *const u8, len: usize) -> &'a str {
   if arg.is_null() || len == 0 {
      return "";
   }
   // SAFETY: as the caller promised.
   let bytes = unsafe { std::slice::from_raw_parts(arg, len) };
   std::str::from_utf8(bytes).unwrap_or("")
}

/// Answers with the picture at the path in `arg` as `data:image/jpeg;base64,...`, or with
/// `error: ...` when it can't be read. A leading `~/` is the home folder.
///
/// # Safety
///
/// Sunbird's export contract: `arg` is `len` bytes, `reply` writes into `slot`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stream_preview(
   arg: *const u8,
   len: usize,
   reply: Option<Reply>,
   slot: *mut c_void,
) {
   // SAFETY: forwarded from Sunbird.
   let path = unsafe { argument(arg, len) }.trim().to_owned();
   let made = catch_unwind(AssertUnwindSafe(|| {
      if path.is_empty() {
         return Err("no picture chosen".to_owned());
      }
      let home = std::env::var_os("HOME").map(PathBuf::from);
      preview::from_file(&preview::expand(&path, home.as_deref()))
   }))
   .unwrap_or_else(|_| Err("the picture's decoder failed".to_owned()));
   let text = match made {
      Ok(made) => made.uri,
      Err(err) => format!("error: {err}"),
   };
   // SAFETY: forwarded from Sunbird.
   unsafe { answer(reply, slot, text.as_bytes()) };
}

/// Answers with one line about the picture at the path in `arg`: its size and whether it goes as
/// it is, or why it can't be used. For the log when the setting changes.
///
/// # Safety
///
/// Sunbird's export contract, as [`hc_stream_preview`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_stream_preview_check(
   arg: *const u8,
   len: usize,
   reply: Option<Reply>,
   slot: *mut c_void,
) {
   // SAFETY: forwarded from Sunbird.
   let path = unsafe { argument(arg, len) }.trim().to_owned();
   let text = catch_unwind(AssertUnwindSafe(|| {
      let home = std::env::var_os("HOME").map(PathBuf::from);
      match preview::from_file(&preview::expand(&path, home.as_deref())) {
         Ok(made) => {
            let (width, height) = made.size;
            format!("ok: {width}x{height}, {} KB JPEG", made.bytes.div_ceil(1024))
         },
         Err(err) => format!("error: {err}"),
      }
   }))
   .unwrap_or_else(|_| "error: the picture's decoder failed".to_owned());
   // SAFETY: forwarded from Sunbird.
   unsafe { answer(reply, slot, text.as_bytes()) };
}
