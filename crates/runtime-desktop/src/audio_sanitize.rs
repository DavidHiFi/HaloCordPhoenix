//! Sanitizes 32-bit IEEE float audio buffers before Windows WASAPI receives them.
//!
//! Discord Phoenix plays audio attachments through `rodio` + `symphonia` + `cpal`
//! directly into WASAPI shared mode (`WAVE_FORMAT_IEEE_FLOAT`), without clamping
//! samples or replacing `NaN`/`Inf`. Malformed float32 WAV files (for example
//! files containing `NaN` and `±3.4e38` samples) play normally in Chromium/Electron
//! because Chromium clamps float output to `[-1.0, 1.0]` and zeroes non-finite
//! samples, whereas raw unsanitized floats sent through WASAPI poison downstream
//! mixers/DAWs (e.g. Ableton Live / VB-Audio) or audio drivers so the sound goes
//! silent while still pegging meters.
//!
//! This module hooks `AudioSes.dll`'s `IAudioClient::Initialize`,
//! `IAudioClient3::InitializeSharedAudioStream`, `IAudioClient::GetService`,
//! `IAudioRenderClient::GetBuffer`, and `IAudioRenderClient::ReleaseBuffer` via
//! `ShadowHook`. On every non-silent float32 `ReleaseBuffer`, non-finite samples
//! become `0.0` and out-of-range samples are clamped to `[-1.0, 1.0]`. Normal
//! finite samples inside `[-1.0, 1.0]` pass through untouched.
//!
//! `sanitize_audio=false` in `launcher.conf` leaves WASAPI buffers untouched.

use std::{
   ffi::c_void,
   path::Path,
   ptr::{
      self,
      NonNull,
   },
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicPtr,
         AtomicU64,
         Ordering,
      },
   },
};

use phoenix_hook::shadowhook::ShadowHook;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
   data1: u32,
   data2: u16,
   data3: u16,
   data4: [u8; 8],
}

static CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
   data1: 0xBCDE_0395,
   data2: 0xE52F,
   data3: 0x467C,
   data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};

static IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
   data1: 0xA956_64D2,
   data2: 0x9614,
   data3: 0x4F35,
   data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};

static IID_IAUDIO_CLIENT: Guid = Guid {
   data1: 0x1CB9_AD4C,
   data2: 0xDBFA,
   data3: 0x4C32,
   data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
};

static IID_IAUDIO_CLIENT3: Guid = Guid {
   data1: 0x7ED4_EE07,
   data2: 0x8E67,
   data3: 0x4CD4,
   data4: [0x8C, 0x1A, 0x2B, 0x7A, 0x59, 0x87, 0xAD, 0x42],
};

static IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
   data1: 0xF294_ACFC,
   data2: 0x3146,
   data3: 0x4483,
   data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
};

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid {
   data1: 0x0000_0003,
   data2: 0x0000,
   data3: 0x0010,
   data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

const CLSCTX_ALL: u32 = 0x17;
const COINIT_MULTITHREADED: u32 = 0x0;
const E_RENDER: u32 = 0;
const E_CONSOLE: u32 = 0;
const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const RPC_E_CHANGED_MODE: i32 = -2_147_417_850; // 0x80010106

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WaveFormatEx {
   w_format_tag:        u16,
   n_channels:          u16,
   n_samples_per_sec:   u32,
   n_avg_bytes_per_sec: u32,
   n_block_align:       u16,
   w_bits_per_sample:   u16,
   cb_size:             u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WaveFormatExtensible {
   format:          WaveFormatEx,
   samples:         u16,
   dw_channel_mask: u32,
   sub_format:      Guid,
}

#[link(name = "ole32")]
unsafe extern "system" {
   fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
   fn CoUninitialize();
   fn CoCreateInstance(
      rclsid: *const Guid,
      p_unk_outer: *mut c_void,
      dw_cls_context: u32,
      riid: *const Guid,
      ppv: *mut *mut c_void,
   ) -> i32;
   fn CoTaskMemFree(pv: *mut c_void);
}

type InitializeFn = unsafe extern "system" fn(
   *mut c_void,
   u32,
   u32,
   i64,
   i64,
   *const WaveFormatEx,
   *const Guid,
) -> i32;

type InitializeSharedFn =
   unsafe extern "system" fn(*mut c_void, u32, u32, *const WaveFormatEx, *const Guid) -> i32;

type GetServiceFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;

type GetBufferFn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32;

type ReleaseBufferFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> i32;

static ORIG_INITIALIZE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_INITIALIZE_SHARED: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_GET_SERVICE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_GET_BUFFER: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_RELEASE_BUFFER: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

static INSTALLED: OnceLock<bool> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(true);
static FIXED_BUFFERS: AtomicU64 = AtomicU64::new(0);
static FIXED_SAMPLES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct PendingBuffer {
   render_client: usize,
   data:          *mut u8,
   frames:        u32,
}

// SAFETY: `data` is a WASAPI render buffer owned by the audio thread between
// `GetBuffer` and `ReleaseBuffer`, only dereferenced on the matching
// `ReleaseBuffer` call.
unsafe impl Send for PendingBuffer {}

/// Small flat tables (Discord holds only a handful of active WASAPI clients).
static CLIENT_FLOAT_CHANNELS: Mutex<Vec<(usize, Option<u16>)>> = Mutex::new(Vec::new());
static RENDER_FLOAT_CHANNELS: Mutex<Vec<(usize, Option<u16>)>> = Mutex::new(Vec::new());
static PENDING_BUFFERS: Mutex<Vec<PendingBuffer>> = Mutex::new(Vec::new());

/// Whether `launcher.conf` leaves the WASAPI audio sanitizer enabled (default
/// `true`; `sanitize_audio=false` disables it).
#[must_use]
pub fn wanted(home: &Path) -> bool {
   std::fs::read_to_string(home.join("launcher.conf")).map_or(true, |text| {
      !text
         .lines()
         .any(|line| line.trim() == "sanitize_audio=false")
   })
}

/// Installs the WASAPI render-buffer sanitizer hooks once.
pub fn install(home: &Path) {
   let on = wanted(home);
   ON.store(on, Ordering::Relaxed);
   if !on {
      log::info!("audio sanitize: off in launcher.conf, WASAPI buffers stay untouched");
      return;
   }
   let _ = INSTALLED.get_or_init(|| match attach_wasapi_hooks() {
      Ok(has_ac3) => {
         log::info!(
            "audio sanitize: hooked WASAPI render client (IAudioClient3={has_ac3}); clamping float32 output to [-1, 1] and zeroing NaN/Inf"
         );
         true
      },
      Err(err) => {
         log::warn!("audio sanitize: could not hook WASAPI render client: {err}");
         false
      },
   });
}

/// Total number of individual float32 samples sanitized so far.
#[cfg(test)]
pub(crate) fn fixed_samples() -> u64 {
   FIXED_SAMPLES.load(Ordering::Relaxed)
}

/// Sanitizes a slice of 32-bit float audio samples in place.
///
/// Non-finite values (`NaN`, `+Inf`, `-Inf`) become `0.0`. Finite values outside
/// `[-1.0, 1.0]` are clamped into `[-1.0, 1.0]`. Returns how many samples changed.
#[inline]
pub(crate) fn sanitize_f32_slice(samples: &mut [f32]) -> u64 {
   let mut fixed = 0_u64;
   for sample in samples {
      let value = *sample;
      if !value.is_finite() {
         *sample = 0.0;
         fixed += 1;
      } else if value > 1.0 {
         *sample = 1.0;
         fixed += 1;
      } else if value < -1.0 {
         *sample = -1.0;
         fixed += 1;
      }
   }
   fixed
}

/// Returns `Some(channels)` if `fmt` describes 32-bit IEEE float PCM.
unsafe fn float32_channels(fmt: *const WaveFormatEx) -> Option<u16> {
   if fmt.is_null() {
      return None;
   }
   // SAFETY: caller passes a valid `WAVEFORMATEX` pointer from WASAPI.
   let base = unsafe { ptr::read_unaligned(fmt) };
   let channels = base.n_channels;
   let bits = base.w_bits_per_sample;
   let block_align = base.n_block_align;
   let expected_align = channels.checked_mul(4)?;
   if channels == 0 || bits != 32 || block_align != expected_align {
      return None;
   }
   match base.w_format_tag {
      WAVE_FORMAT_IEEE_FLOAT => Some(channels),
      WAVE_FORMAT_EXTENSIBLE if base.cb_size >= 22 => {
         // SAFETY: `w_format_tag == WAVE_FORMAT_EXTENSIBLE` and `cb_size >= 22`
         // guarantees `WAVEFORMATEXTENSIBLE` bytes are readable.
         let ext = unsafe { ptr::read_unaligned(fmt.cast::<WaveFormatExtensible>()) };
         let sub_format = ext.sub_format;
         (sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT).then_some(channels)
      },
      _ => None,
   }
}

fn set_map_entry(map: &Mutex<Vec<(usize, Option<u16>)>>, key: usize, value: Option<u16>) {
   let mut guard = map.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(slot) = guard.iter_mut().find(|(k, _)| *k == key) {
      slot.1 = value;
   } else {
      if guard.len() >= 64 {
         guard.remove(0);
      }
      guard.push((key, value));
   }
}

fn get_map_entry(map: &Mutex<Vec<(usize, Option<u16>)>>, key: usize) -> Option<u16> {
   let guard = map.lock().unwrap_or_else(PoisonError::into_inner);
   guard.iter().find(|(k, _)| *k == key).and_then(|(_, v)| *v)
}

unsafe extern "system" fn detour_initialize(
   this: *mut c_void,
   share_mode: u32,
   stream_flags: u32,
   buffer_duration: i64,
   periodicity: i64,
   format: *const WaveFormatEx,
   session_guid: *const Guid,
) -> i32 {
   // SAFETY: `ORIG_INITIALIZE` is populated by `ShadowHook::attach_into` before
   // the detour is reachable.
   let orig: InitializeFn =
      unsafe { std::mem::transmute(ORIG_INITIALIZE.load(Ordering::Acquire)) };
   let hr = unsafe {
      orig(
         this,
         share_mode,
         stream_flags,
         buffer_duration,
         periodicity,
         format,
         session_guid,
      )
   };
   if hr >= 0 {
      // SAFETY: `format` was just accepted by `IAudioClient::Initialize`.
      let channels = unsafe { float32_channels(format) };
      set_map_entry(&CLIENT_FLOAT_CHANNELS, this as usize, channels);
   }
   hr
}

unsafe extern "system" fn detour_initialize_shared(
   this: *mut c_void,
   stream_flags: u32,
   period_in_frames: u32,
   format: *const WaveFormatEx,
   session_guid: *const Guid,
) -> i32 {
   // SAFETY: `ORIG_INITIALIZE_SHARED` is populated before the detour runs.
   let orig: InitializeSharedFn =
      unsafe { std::mem::transmute(ORIG_INITIALIZE_SHARED.load(Ordering::Acquire)) };
   let hr = unsafe { orig(this, stream_flags, period_in_frames, format, session_guid) };
   if hr >= 0 {
      // SAFETY: `format` was accepted by `InitializeSharedAudioStream`.
      let channels = unsafe { float32_channels(format) };
      set_map_entry(&CLIENT_FLOAT_CHANNELS, this as usize, channels);
   }
   hr
}

unsafe extern "system" fn detour_get_service(
   this: *mut c_void,
   riid: *const Guid,
   ppv: *mut *mut c_void,
) -> i32 {
   // SAFETY: `ORIG_GET_SERVICE` is populated before the detour runs.
   let orig: GetServiceFn =
      unsafe { std::mem::transmute(ORIG_GET_SERVICE.load(Ordering::Acquire)) };
   let hr = unsafe { orig(this, riid, ppv) };
   if hr >= 0 && !riid.is_null() && !ppv.is_null() {
      // SAFETY: `riid` and `ppv` are valid pointers checked above.
      let is_render = unsafe { ptr::read_unaligned(riid) == IID_IAUDIO_RENDER_CLIENT };
      let render_ptr = unsafe { *ppv };
      if is_render && !render_ptr.is_null() {
         let channels = get_map_entry(&CLIENT_FLOAT_CHANNELS, this as usize);
         set_map_entry(&RENDER_FLOAT_CHANNELS, render_ptr as usize, channels);
      }
   }
   hr
}

unsafe extern "system" fn detour_get_buffer(
   this: *mut c_void,
   num_frames_requested: u32,
   pp_data: *mut *mut u8,
) -> i32 {
   // SAFETY: `ORIG_GET_BUFFER` is populated before the detour runs.
   let orig: GetBufferFn = unsafe { std::mem::transmute(ORIG_GET_BUFFER.load(Ordering::Acquire)) };
   let hr = unsafe { orig(this, num_frames_requested, pp_data) };
   if hr >= 0 && !pp_data.is_null() {
      // SAFETY: `GetBuffer` succeeded and wrote the buffer pointer to `pp_data`.
      let data = unsafe { *pp_data };
      if !data.is_null() && num_frames_requested > 0 {
         let key = this as usize;
         let mut guard = PENDING_BUFFERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         if let Some(slot) = guard.iter_mut().find(|entry| entry.render_client == key) {
            slot.data = data;
            slot.frames = num_frames_requested;
         } else {
            if guard.len() >= 64 {
               guard.remove(0);
            }
            guard.push(PendingBuffer {
               render_client: key,
               data,
               frames:        num_frames_requested,
            });
         }
      }
   }
   hr
}

unsafe extern "system" fn detour_release_buffer(
   this: *mut c_void,
   num_frames_written: u32,
   dw_flags: u32,
) -> i32 {
   let pending = {
      let key = this as usize;
      let mut guard = PENDING_BUFFERS
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      guard
         .iter()
         .position(|entry| entry.render_client == key)
         .map(|idx| guard.swap_remove(idx))
   };

   if ON.load(Ordering::Relaxed)
      && num_frames_written > 0
      && (dw_flags & AUDCLNT_BUFFERFLAGS_SILENT) == 0
      && let Some(buf) = pending
      && let Some(channels) = get_map_entry(&RENDER_FLOAT_CHANNELS, this as usize)
   {
      let frames = num_frames_written.min(buf.frames) as usize;
      let sample_count = frames.saturating_mul(usize::from(channels));
      if sample_count > 0 && !buf.data.is_null() {
         // SAFETY: `buf.data` is the WASAPI float32 render buffer of at least
         // `frames * channels` `f32` samples, exclusively held by the caller
         // until original `ReleaseBuffer` runs below.
         let slice = unsafe { std::slice::from_raw_parts_mut(buf.data.cast::<f32>(), sample_count) };
         let fixed = sanitize_f32_slice(slice);
         if fixed > 0 {
            let total_samples = FIXED_SAMPLES.fetch_add(fixed, Ordering::Relaxed) + fixed;
            let total_buffers = FIXED_BUFFERS.fetch_add(1, Ordering::Relaxed) + 1;
            if total_buffers.is_power_of_two() {
               log::info!(
                  "audio sanitize: fixed {fixed} bad float32 samples in WASAPI buffer ({total_samples} samples across {total_buffers} buffers so far)"
               );
            }
         }
      }
   }

   // SAFETY: `ORIG_RELEASE_BUFFER` is populated before the detour runs.
   let orig: ReleaseBufferFn =
      unsafe { std::mem::transmute(ORIG_RELEASE_BUFFER.load(Ordering::Acquire)) };
   unsafe { orig(this, num_frames_written, dw_flags) }
}

unsafe fn com_release(obj: *mut c_void) {
   if obj.is_null() {
      return;
   }
   // SAFETY: `obj` is a valid COM interface pointer whose vtable slot 2 is `Release`.
   let vtbl = unsafe { *(obj as *const *const usize) };
   let release: unsafe extern "system" fn(*mut c_void) -> u32 =
      unsafe { std::mem::transmute(*vtbl.add(2)) };
   unsafe { release(obj) };
}

struct WasapiVtables {
   ac_init:        *mut c_void,
   ac_init_shared: Option<*mut c_void>,
   ac_get_service: *mut c_void,
   rc_get_buffer:  *mut c_void,
   rc_release:     *mut c_void,
}

fn probe_wasapi_vtables() -> Result<WasapiVtables, String> {
   // SAFETY: COM initialization for this thread; balanced with `CoUninitialize`
   // only when `CoInitializeEx` returns `S_OK` or `S_FALSE`.
   let hr_init = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
   let need_uninit = hr_init == 0 || hr_init == 1;
   if hr_init < 0 && hr_init != RPC_E_CHANGED_MODE {
      return Err(format!("CoInitializeEx failed: {hr_init:#x}"));
   }

   let result = (|| -> Result<WasapiVtables, String> {
      let mut enumerator: *mut c_void = ptr::null_mut();
      // SAFETY: valid CLSID/IID pointers and out pointer.
      let hr = unsafe {
         CoCreateInstance(
            &raw const CLSID_MM_DEVICE_ENUMERATOR,
            ptr::null_mut(),
            CLSCTX_ALL,
            &raw const IID_IMM_DEVICE_ENUMERATOR,
            &raw mut enumerator,
         )
      };
      if hr < 0 || enumerator.is_null() {
         return Err(format!("CoCreateInstance(MMDeviceEnumerator) failed: {hr:#x}"));
      }

      let res = (|| -> Result<WasapiVtables, String> {
         // SAFETY: `IMMDeviceEnumerator::GetDefaultAudioEndpoint` is vtable slot 4.
         let enum_vtbl = unsafe { *(enumerator as *const *const *mut c_void) };
         let get_default: unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            *mut *mut c_void,
         ) -> i32 = unsafe { std::mem::transmute(*enum_vtbl.add(4)) };

         let mut device: *mut c_void = ptr::null_mut();
         let hr = unsafe { get_default(enumerator, E_RENDER, E_CONSOLE, &raw mut device) };
         if hr < 0 || device.is_null() {
            return Err(format!("GetDefaultAudioEndpoint(eRender) failed: {hr:#x}"));
         }

         let res = (|| -> Result<WasapiVtables, String> {
            // SAFETY: `IMMDevice::Activate` is vtable slot 3.
            let dev_vtbl = unsafe { *(device as *const *const *mut c_void) };
            let activate: unsafe extern "system" fn(
               *mut c_void,
               *const Guid,
               u32,
               *mut c_void,
               *mut *mut c_void,
            ) -> i32 = unsafe { std::mem::transmute(*dev_vtbl.add(3)) };

            let mut audio_client: *mut c_void = ptr::null_mut();
            let hr = unsafe {
               activate(
                  device,
                  &raw const IID_IAUDIO_CLIENT,
                  CLSCTX_ALL,
                  ptr::null_mut(),
                  &raw mut audio_client,
               )
            };
            if hr < 0 || audio_client.is_null() {
               return Err(format!("IMMDevice::Activate(IAudioClient) failed: {hr:#x}"));
            }

            let res = (|| -> Result<WasapiVtables, String> {
               // SAFETY: `IAudioClient` vtable slots: 3=Initialize, 8=GetMixFormat, 14=GetService.
               let ac_vtbl = unsafe { *(audio_client as *const *const *mut c_void) };
               let ac_init = unsafe { *ac_vtbl.add(3) };
               let ac_get_service = unsafe { *ac_vtbl.add(14) };
               let get_mix_format: unsafe extern "system" fn(
                  *mut c_void,
                  *mut *mut WaveFormatEx,
               ) -> i32 = unsafe { std::mem::transmute(*ac_vtbl.add(8)) };
               let init_fn: InitializeFn = unsafe { std::mem::transmute(ac_init) };
               let get_service_fn: GetServiceFn = unsafe { std::mem::transmute(ac_get_service) };

               // Optionally locate `IAudioClient3::InitializeSharedAudioStream` (slot 20).
               let qi: unsafe extern "system" fn(
                  *mut c_void,
                  *const Guid,
                  *mut *mut c_void,
               ) -> i32 = unsafe { std::mem::transmute(*ac_vtbl) };
               let mut ac3: *mut c_void = ptr::null_mut();
               let ac_init_shared = if unsafe {
                  qi(audio_client, &raw const IID_IAUDIO_CLIENT3, &raw mut ac3)
               } >= 0
                  && !ac3.is_null()
               {
                  // SAFETY: `IAudioClient3::InitializeSharedAudioStream` is vtable slot 20.
                  let ac3_vtbl = unsafe { *(ac3 as *const *const *mut c_void) };
                  let ptr = unsafe { *ac3_vtbl.add(20) };
                  unsafe { com_release(ac3) };
                  (!ptr.is_null()).then_some(ptr)
               } else {
                  None
               };

               let mut mix_fmt: *mut WaveFormatEx = ptr::null_mut();
               let hr = unsafe { get_mix_format(audio_client, &raw mut mix_fmt) };
               if hr < 0 || mix_fmt.is_null() {
                  return Err(format!("IAudioClient::GetMixFormat failed: {hr:#x}"));
               }

               let hr = unsafe {
                  init_fn(
                     audio_client,
                     AUDCLNT_SHAREMODE_SHARED,
                     0,
                     0,
                     0,
                     mix_fmt,
                     ptr::null(),
                  )
               };
               // SAFETY: `mix_fmt` was allocated by `GetMixFormat`.
               unsafe { CoTaskMemFree(mix_fmt.cast()) };
               if hr < 0 {
                  return Err(format!("IAudioClient::Initialize(shared) failed: {hr:#x}"));
               }

               let mut render_client: *mut c_void = ptr::null_mut();
               let hr = unsafe {
                  get_service_fn(
                     audio_client,
                     &raw const IID_IAUDIO_RENDER_CLIENT,
                     &raw mut render_client,
                  )
               };
               if hr < 0 || render_client.is_null() {
                  return Err(format!("IAudioClient::GetService(IAudioRenderClient) failed: {hr:#x}"));
               }

               // SAFETY: `IAudioRenderClient` vtable slots: 3=GetBuffer, 4=ReleaseBuffer.
               let rc_vtbl = unsafe { *(render_client as *const *const *mut c_void) };
               let rc_get_buffer = unsafe { *rc_vtbl.add(3) };
               let rc_release = unsafe { *rc_vtbl.add(4) };
               unsafe { com_release(render_client) };

               if ac_init.is_null()
                  || ac_get_service.is_null()
                  || rc_get_buffer.is_null()
                  || rc_release.is_null()
               {
                  return Err("one or more WASAPI vtable entries were null".to_owned());
               }

               Ok(WasapiVtables {
                  ac_init,
                  ac_init_shared,
                  ac_get_service,
                  rc_get_buffer,
                  rc_release,
               })
            })();

            unsafe { com_release(audio_client) };
            res
         })();

         unsafe { com_release(device) };
         res
      })();

      unsafe { com_release(enumerator) };
      res
   })();

   if need_uninit {
      // SAFETY: paired with `CoInitializeEx` above.
      unsafe { CoUninitialize() };
   }
   result
}

fn attach_one(
   name: &str,
   target: *mut c_void,
   detour: *mut c_void,
   slot: &'static AtomicPtr<c_void>,
) -> Result<(), String> {
   let target = NonNull::new(target).ok_or_else(|| format!("{name}: null target"))?;
   let detour = NonNull::new(detour).ok_or_else(|| format!("{name}: null detour"))?;
   // SAFETY: `target` is a real COM method entry in `AudioSes.dll` and `detour`
   // matches its exact `extern "system"` ABI.
   let hook = unsafe { ShadowHook::attach_into(target, detour, slot) }
      .map_err(|err| format!("{name}: {err}"))?;
   std::mem::forget(hook);
   Ok(())
}

fn attach_wasapi_hooks() -> Result<bool, String> {
   let vtables = probe_wasapi_vtables()?;
   attach_one(
      "IAudioClient::Initialize",
      vtables.ac_init,
      detour_initialize as *const () as *mut c_void,
      &ORIG_INITIALIZE,
   )?;
   let has_ac3 = if let Some(ac_init_shared) = vtables.ac_init_shared {
      match attach_one(
         "IAudioClient3::InitializeSharedAudioStream",
         ac_init_shared,
         detour_initialize_shared as *const () as *mut c_void,
         &ORIG_INITIALIZE_SHARED,
      ) {
         Ok(()) => true,
         Err(err) => {
            log::warn!("audio sanitize: optional {err}");
            false
         },
      }
   } else {
      false
   };
   attach_one(
      "IAudioClient::GetService",
      vtables.ac_get_service,
      detour_get_service as *const () as *mut c_void,
      &ORIG_GET_SERVICE,
   )?;
   attach_one(
      "IAudioRenderClient::GetBuffer",
      vtables.rc_get_buffer,
      detour_get_buffer as *const () as *mut c_void,
      &ORIG_GET_BUFFER,
   )?;
   attach_one(
      "IAudioRenderClient::ReleaseBuffer",
      vtables.rc_release,
      detour_release_buffer as *const () as *mut c_void,
      &ORIG_RELEASE_BUFFER,
   )?;
   Ok(has_ac3)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sanitize_f32_replaces_nan_inf_and_clamps_ouch_samples() {
      let mut samples = [
         f32::NAN,
         -f32::NAN,
         f32::INFINITY,
         f32::NEG_INFINITY,
         -1.178e38,
         3.40282e38,
         -1.0,
         -0.25,
         0.0,
         0.5,
         1.0,
      ];
      let fixed = sanitize_f32_slice(&mut samples);
      assert_eq!(fixed, 6);
      assert_eq!(
         samples,
         [0.0, 0.0, 0.0, 0.0, -1.0, 1.0, -1.0, -0.25, 0.0, 0.5, 1.0]
      );
      assert!(samples.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
   }

   #[test]
   fn parses_ieee_float_and_extensible_formats() {
      let ieee = WaveFormatEx {
         w_format_tag:        WAVE_FORMAT_IEEE_FLOAT,
         n_channels:          2,
         n_samples_per_sec:   48_000,
         n_avg_bytes_per_sec: 384_000,
         n_block_align:       8,
         w_bits_per_sample:   32,
         cb_size:             0,
      };
      // SAFETY: `ieee` is a valid `WaveFormatEx`.
      assert_eq!(unsafe { float32_channels(&raw const ieee) }, Some(2));

      let ext = WaveFormatExtensible {
         format:          WaveFormatEx {
            w_format_tag:        WAVE_FORMAT_EXTENSIBLE,
            n_channels:          2,
            n_samples_per_sec:   48_000,
            n_avg_bytes_per_sec: 384_000,
            n_block_align:       8,
            w_bits_per_sample:   32,
            cb_size:             22,
         },
         samples:         32,
         dw_channel_mask: 3,
         sub_format:      KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
      };
      // SAFETY: `ext` is a valid `WaveFormatExtensible`.
      assert_eq!(
         unsafe { float32_channels((&raw const ext).cast::<WaveFormatEx>()) },
         Some(2)
      );

      let pcm16 = WaveFormatEx {
         w_format_tag:        1,
         n_channels:          2,
         n_samples_per_sec:   48_000,
         n_avg_bytes_per_sec: 192_000,
         n_block_align:       4,
         w_bits_per_sample:   16,
         cb_size:             0,
      };
      // SAFETY: `pcm16` is a valid `WaveFormatEx`.
      assert_eq!(unsafe { float32_channels(&raw const pcm16) }, None);
   }

   #[test]
   fn hooks_real_wasapi_render_client_and_sanitizes_ouch_buffer() {
      let dir = std::env::temp_dir();
      install(&dir);
      assert_eq!(INSTALLED.get().copied(), Some(true));

      let before = fixed_samples();
      // Open a fresh WASAPI render client (never calling Start so zero audible
      // sound plays on the user's speakers!) and feed NaN + ±3.4e38 samples
      // into GetBuffer -> ReleaseBuffer to prove the hook sanitizes them live.
      let hr_init = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
      let need_uninit = hr_init == 0 || hr_init == 1;
      assert!(hr_init >= 0 || hr_init == RPC_E_CHANGED_MODE);

      let mut enumerator: *mut c_void = ptr::null_mut();
      assert!(
         unsafe {
            CoCreateInstance(
               &raw const CLSID_MM_DEVICE_ENUMERATOR,
               ptr::null_mut(),
               CLSCTX_ALL,
               &raw const IID_IMM_DEVICE_ENUMERATOR,
               &raw mut enumerator,
            )
         } >= 0
      );
      let enum_vtbl = unsafe { *(enumerator as *const *const *mut c_void) };
      let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
         unsafe { std::mem::transmute(*enum_vtbl.add(4)) };
      let mut device: *mut c_void = ptr::null_mut();
      assert!(unsafe { get_default(enumerator, E_RENDER, E_CONSOLE, &raw mut device) } >= 0);

      let dev_vtbl = unsafe { *(device as *const *const *mut c_void) };
      let activate: unsafe extern "system" fn(
         *mut c_void,
         *const Guid,
         u32,
         *mut c_void,
         *mut *mut c_void,
      ) -> i32 = unsafe { std::mem::transmute(*dev_vtbl.add(3)) };
      let mut audio_client: *mut c_void = ptr::null_mut();
      assert!(
         unsafe {
            activate(
               device,
               &raw const IID_IAUDIO_CLIENT,
               CLSCTX_ALL,
               ptr::null_mut(),
               &raw mut audio_client,
            )
         } >= 0
      );

      let ac_vtbl = unsafe { *(audio_client as *const *const *mut c_void) };
      let init_fn: InitializeFn = unsafe { std::mem::transmute(*ac_vtbl.add(3)) };
      let get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut WaveFormatEx) -> i32 =
         unsafe { std::mem::transmute(*ac_vtbl.add(8)) };
      let get_service_fn: GetServiceFn = unsafe { std::mem::transmute(*ac_vtbl.add(14)) };

      let mut mix_fmt: *mut WaveFormatEx = ptr::null_mut();
      assert!(unsafe { get_mix_format(audio_client, &raw mut mix_fmt) } >= 0);
      let channels = unsafe { float32_channels(mix_fmt) }.expect("shared mix format is f32");
      assert!(
         unsafe {
            init_fn(
               audio_client,
               AUDCLNT_SHAREMODE_SHARED,
               0,
               0,
               0,
               mix_fmt,
               ptr::null(),
            )
         } >= 0
      );
      unsafe { CoTaskMemFree(mix_fmt.cast()) };

      let mut render_client: *mut c_void = ptr::null_mut();
      assert!(
         unsafe {
            get_service_fn(
               audio_client,
               &raw const IID_IAUDIO_RENDER_CLIENT,
               &raw mut render_client,
            )
         } >= 0
      );

      let rc_vtbl = unsafe { *(render_client as *const *const *mut c_void) };
      let get_buffer: GetBufferFn = unsafe { std::mem::transmute(*rc_vtbl.add(3)) };
      let release_buffer: ReleaseBufferFn = unsafe { std::mem::transmute(*rc_vtbl.add(4)) };

      let frames = 16_u32;
      let mut data_ptr: *mut u8 = ptr::null_mut();
      assert!(unsafe { get_buffer(render_client, frames, &raw mut data_ptr) } >= 0);
      assert!(!data_ptr.is_null());

      let total = (frames as usize) * usize::from(channels);
      let slice = unsafe { std::slice::from_raw_parts_mut(data_ptr.cast::<f32>(), total) };
      for (i, s) in slice.iter_mut().enumerate() {
         *s = match i % 4 {
            0 => f32::NAN,
            1 => -3.4e38,
            2 => 3.4e38,
            _ => 0.25,
         };
      }

      // ReleaseBuffer triggers our hook which sanitizes the buffer in place!
      assert!(unsafe { release_buffer(render_client, frames, 0) } >= 0);

      let after = fixed_samples();
      let expected_fixed = (total * 3) / 4;
      assert!(
         after >= before + expected_fixed as u64,
         "expected at least {expected_fixed} sanitized samples, got {}",
         after - before
      );

      unsafe {
         com_release(render_client);
         com_release(audio_client);
         com_release(device);
         com_release(enumerator);
         if need_uninit {
            CoUninitialize();
         }
      }
   }
}
