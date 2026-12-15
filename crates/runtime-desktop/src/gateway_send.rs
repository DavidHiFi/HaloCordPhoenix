// hooks libdiscord_gateway's SocketSink::start_send vtable slot for
// phoenix.gateway.onSend, and its streams' poll_next to hand the gateway the
// events plugins enqueue

use std::{
   collections::VecDeque,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   path::{
      Path,
      PathBuf,
   },
   ptr,
   slice,
   str,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
   },
   task::Waker,
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::gateway::{
   SendAction,
   observe_send,
};
use phoenix_sigs::{
   Found,
   locate::gateway::{
      self,
      GatewayRecv,
      WS_MESSAGE_TEXT_TAG,
   },
};
use serde::Serialize;
use serde_json::value::RawValue;

use crate::{
   discord::{
      HostAllocFn,
      HostDeallocFn,
      RawVec,
      host_allocator,
   },
   located::LazyIndex,
};

const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[repr(C)]
struct RawWsMessage {
   tag:     u64,
   payload: RawVec,
}

// sret in arg 0, self in arg 1, indirect WsMessage* in arg 2 on both Win64 and SysV
type StartSendFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut RawWsMessage) -> *mut c_void;

struct Installed {
   start_send:   StartSendFn,
   ok_tag:       u64,
   host_alloc:   Option<HostAllocFn>,
   host_dealloc: Option<HostDeallocFn>,
}

static INSTALLED: OnceLock<Installed> = OnceLock::new();

// out (Poll<Option<WsMessage>>, sret), self, &mut Context
type PollNextFn = unsafe extern "C" fn(*mut RawWsMessage, *mut c_void, *mut c_void) -> *mut c_void;

const POLL_NEXT_DETOURS: [PollNextFn; 2] = [poll_next_detour::<0>, poll_next_detour::<1>];
static POLL_NEXT: [OnceLock<PollNextFn>; 2] = [OnceLock::new(), OnceLock::new()];

// heartbeat acks wake each gateway stream about every 41 s, so one quiet for
// longer is closed
const STREAM_IDLE: Duration = Duration::from_secs(120);

/// A frame for each stream open when it was queued. Desktop opens a gateway
/// per signed-in account, and nothing here tells which account a frame is
/// for, so every one gets it, and the others ignore a nonce they never sent.
struct Frame {
   /// A frame queued while no socket is open must not land on the next one's
   /// handshake, nor outlive its queue entry in `phoenix_runtime::gateway`.
   expires: Instant,
   text:    String,
   streams: Vec<usize>,
}

struct Stream {
   at:            usize,
   polled:        Instant,
   waker:         Waker,
   /// Set when the last poll returned an injected frame so the next poll yields
   /// to the real socket instead of starving it.
   injected_last: bool,
}

static FRAMES: Mutex<VecDeque<Frame>> = Mutex::new(VecDeque::new());
static STREAMS: Mutex<Vec<Stream>> = Mutex::new(Vec::new());

#[derive(Serialize)]
struct Dispatch<'a, T> {
   op: u8,
   s:  Option<u64>,
   t:  &'a str,
   d:  &'a T,
}

/// Hooks the gateway's sends; `home` is phoenix's home, beside Phoenix's
/// `accounts.json`, read from the first frame on.
pub fn install(image: &Image<'static>, ix: &LazyIndex<'_>, home: &Path) {
   know_home(home);
   let found = match crate::located::get("gateway::send", || gateway::send(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("gateway send: {err}, phoenix.gateway.onSend inactive");
         return;
      },
   };
   // located first, since the start_send swap hides the SocketSink
   let recv = crate::located::get("gateway::recv", || gateway::recv(ix));

   let (start_send_addr, detour_addr) = if crate::X86_CODE {
      (found.start_send_fn, start_send_detour as *const () as usize)
   } else {
      let (Some(orig), Some(detour)) = (
         phoenix_hook::image::sret_caller(found.start_send_fn),
         phoenix_hook::image::sret_callee(start_send_detour as *const () as usize),
      ) else {
         log::warn!("gateway send: no memory for arm64 sret thunks");
         return;
      };
      (orig, detour)
   };

   let (host_alloc, host_dealloc) = host_allocator();
   // SAFETY: start_send_addr is the verified SocketSink::start_send entry (or
   // its arm64 sret_caller thunk).
   let start_send = unsafe { std::mem::transmute::<usize, StartSendFn>(start_send_addr) };
   let _ = INSTALLED.set(Installed {
      start_send,
      ok_tag: found.ok_tag,
      host_alloc,
      host_dealloc,
   });

   let writes = found
      .start_send_slots
      .iter()
      .map(|&slot| (slot, detour_addr))
      .collect::<Vec<_>>();
   // SAFETY: each slot is a verified .rdata vtable slot holding start_send_fn.
   match unsafe { image.swap_words(&writes) } {
      Ok(_) => log::info!(
         "gateway send: hooked {} SocketSink::start_send slots",
         found.start_send_slots.len(),
      ),
      Err(err) => log::error!("gateway send: failed to swap vtable slots: {err}"),
   }

   install_recv(image, recv, host_alloc.is_some());
}

fn install_recv(image: &Image<'static>, located: Found<GatewayRecv>, can_alloc: bool) {
   if !can_alloc {
      log::warn!("gateway receive: no host allocator, frames can't be injected");
      return;
   }
   let streams = match located {
      Ok(found) => found.streams,
      Err(err) => {
         log::warn!("gateway receive: {err}, frames can't be injected");
         return;
      },
   };
   if streams.len() > POLL_NEXT_DETOURS.len() {
      log::warn!(
         "gateway receive: {} streams, expected at most 2",
         streams.len()
      );
      return;
   }

   let mut writes = Vec::new();
   for ((stream, detour), original) in streams.iter().zip(POLL_NEXT_DETOURS).zip(&POLL_NEXT) {
      let (poll_next, detour) = if crate::X86_CODE {
         (Some(stream.poll_next), Some(detour as *const () as usize))
      } else {
         (
            phoenix_hook::image::sret_caller(stream.poll_next),
            phoenix_hook::image::sret_callee(detour as *const () as usize),
         )
      };
      let (Some(poll_next), Some(detour)) = (poll_next, detour) else {
         log::warn!("gateway receive: no memory for arm64 sret thunks");
         return;
      };
      // SAFETY: poll_next is a verified dyn Stream poll_next entry (or its
      // arm64 sret_caller thunk).
      let _ = original.set(unsafe { std::mem::transmute::<usize, PollNextFn>(poll_next) });
      writes.extend(stream.slots.iter().map(|&slot| (slot, detour)));
   }
   // SAFETY: each slot is a verified vtable slot holding its stream's
   // poll_next.
   match unsafe { image.swap_words(&writes) } {
      Ok(_) => {
         log::info!(
            "gateway receive: hooked {} stream poll_next slots",
            writes.len()
         );
      },
      Err(err) => log::error!("gateway receive: failed to swap vtable slots: {err}"),
   }
}

/// Hands each open gateway a dispatch frame for `event` with `data` as its
/// `d`, until `expires`. It carries no sequence number, so heartbeats and
/// resumes keep Discord's.
pub fn inject_raw(event: &str, data: &str, expires: Instant) {
   if POLL_NEXT[0].get().is_none() {
      return;
   }
   let Ok(raw) = RawValue::from_string(data.to_owned()) else {
      return;
   };
   if let Ok(frame) = encode_dispatch(event, &raw) {
      queue_frame(frame, expires);
   }
}

fn encode_dispatch(event: &str, data: &impl Serialize) -> serde_json::Result<String> {
   serde_json::to_string(&Dispatch {
      op: 0,
      s:  None,
      t:  event,
      d:  data,
   })
}

fn queue_frame(frame: String, expires: Instant) {
   let open = {
      let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
      streams.retain(|stream| stream.polled.elapsed() < STREAM_IDLE);
      streams
         .iter()
         .map(|stream| (stream.at, stream.waker.clone()))
         .collect::<Vec<_>>()
   };
   if open.is_empty() {
      return;
   }
   {
      let mut frames = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
      prune_frames(&mut frames, Instant::now());
      frames.push_back(Frame {
         expires,
         text: frame,
         streams: open.iter().map(|(at, _)| *at).collect(),
      });
   }
   for (_, waker) in open {
      waker.wake();
   }
}

fn record_poll(streams: &mut Vec<Stream>, at: usize, waker: &Waker, now: Instant) -> bool {
   if let Some(stream) = streams.iter_mut().find(|stream| stream.at == at) {
      stream.polled = now;
      if !stream.waker.will_wake(waker) {
         stream.waker.clone_from(waker);
      }
      std::mem::replace(&mut stream.injected_last, false)
   } else {
      streams.retain(|stream| now.saturating_duration_since(stream.polled) < STREAM_IDLE);
      streams.push(Stream {
         at,
         polled: now,
         waker: waker.clone(),
         injected_last: false,
      });
      false
   }
}

fn prune_frames(frames: &mut VecDeque<Frame>, now: Instant) {
   frames.retain(|frame| now < frame.expires && !frame.streams.is_empty());
}

fn has_pending_frame(frames: &mut VecDeque<Frame>, at: usize, now: Instant) -> bool {
   prune_frames(frames, now);
   frames.iter().any(|frame| frame.streams.contains(&at))
}

fn take_frame(frames: &mut VecDeque<Frame>, at: usize, now: Instant) -> Option<String> {
   prune_frames(frames, now);
   frames.iter_mut().find_map(|frame| {
      let index = frame.streams.iter().position(|&stream| stream == at)?;
      frame.streams.swap_remove(index);
      Some(frame.text.clone())
   })
}

unsafe extern "C" fn poll_next_detour<const STREAM: usize>(
   out: *mut RawWsMessage,
   this: *mut c_void,
   cx: *mut c_void,
) -> *mut c_void {
   let original = POLL_NEXT[STREAM]
      .get()
      .expect("poll_next_detour only runs after POLL_NEXT is set");

   let injected = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: cx is the poll's &mut Context, whose first word is its &Waker.
      let waker = unsafe { &**cx.cast::<*const Waker>() };
      let at = this.addr();
      let yield_to_real = {
         let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
         record_poll(&mut streams, at, waker, Instant::now())
      };
      if yield_to_real {
         let pending = {
            let mut frames = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
            has_pending_frame(&mut frames, at, Instant::now())
         };
         if pending {
            waker.wake_by_ref();
         }
         return false;
      }
      let frame = {
         let mut frames = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
         take_frame(&mut frames, at, Instant::now())
      };
      let Some(frame) = frame else {
         return false;
      };
      // SAFETY: out is the caller's Poll<Option<WsMessage>> slot, and
      // Ready(Some(Text)) shares WsMessage's layout.
      let written = unsafe { write_host_text(out, frame.as_bytes()) };
      if written {
         let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
         if let Some(stream) = streams.iter_mut().find(|stream| stream.at == at) {
            stream.injected_last = true;
         }
      }
      written
   }))
   .unwrap_or_else(|_| {
      log::error!("gateway receive: poll_next_detour panicked");
      false
   });

   if injected {
      return out.cast();
   }
   // SAFETY: forwards to the stream's original poll_next.
   unsafe { original(out, this, cx) }
}

unsafe fn write_host_text(out: *mut RawWsMessage, text: &[u8]) -> bool {
   let Some(alloc) = INSTALLED.get().and_then(|installed| installed.host_alloc) else {
      return false;
   };
   // SAFETY: host __rust_alloc(len, 1), freed by the gateway when it drops
   // the String.
   let ptr = unsafe { alloc(text.len(), 1) };
   if ptr.is_null() {
      return false;
   }
   // SAFETY: freshly allocated buffer of text.len() bytes.
   unsafe { ptr::copy_nonoverlapping(text.as_ptr(), ptr, text.len()) };
   // SAFETY: out is writable for a WsMessage.
   unsafe {
      out.write(RawWsMessage {
         tag:     WS_MESSAGE_TEXT_TAG,
         payload: RawVec {
            cap: text.len(),
            ptr,
            len: text.len(),
         },
      });
   }
   true
}

/// The account each gateway socket speaks for, by the socket's address, told
/// by the credential its Identify or Resume carried. Desktop keeps a socket
/// per signed-in account: an account's newer handshake retires its older
/// socket, and nothing else does, so each binding lasts as long as its
/// socket.
static SOCKET_ACCOUNTS: Mutex<VecDeque<(usize, u64)>> = Mutex::new(VecDeque::new());

/// The account the socket at `at` speaks for, for a frame that may carry a
/// presence or the account's own voice state, Go Live or Stream Watch (`None`
/// for any other). An Identify or Resume names it by its credential, compared
/// with each signed-in account's own and not kept; a socket never told is not
/// counted.
fn socket_account(at: usize, text: &str) -> Option<u64> {
   socket_account_in(&SOCKET_ACCOUNTS, at, text, |credential| {
      signed_in_accounts().into_iter().find(|account| {
         crate::clients::signed_in_credentials_of(&account.to_string())
            .iter()
            .any(|held| held.as_slice() == credential.as_bytes())
      })
   })
}

/// [`socket_account`] over `sockets`, with `named` telling the signed-in
/// account a credential belongs to.
fn socket_account_in(
   sockets: &Mutex<VecDeque<(usize, u64)>>,
   at: usize,
   text: &str,
   named: impl FnOnce(&str) -> Option<u64>,
) -> Option<u64> {
   let resumes = text.contains("\"op\":6");
   let counted =
      phoenix_runtime::own_presence::wants(text) || phoenix_runtime::voice_self::wants(text);
   if !counted && !resumes {
      return None;
   }
   let Some(credential) = phoenix_runtime::own_presence::credential(text) else {
      return sockets
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .iter()
         .find(|(socket, _)| *socket == at)
         .map(|(_, account)| *account);
   };
   let account = named(&credential);
   drop(credential);
   // A new session carries none of the account's watches; a Resume of the
   // same one keeps them.
   phoenix_runtime::voice_self::handshake(account, text);
   let mut sockets = sockets.lock().unwrap_or_else(PoisonError::into_inner);
   sockets.retain(|(socket, _)| *socket != at);
   let account = account?;
   sockets.retain(|(_, held)| *held != account);
   sockets.push_back((at, account));
   drop(sockets);
   Some(account)
}

/// Phoenix's data folder, holding `accounts.json`, known from the send hook's
/// install: Discord may identify before the runtime starts on its own thread.
static FILES_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Takes phoenix's `home`, whose parent is Phoenix's data folder (as
/// [`phoenix_runtime::State::files_dir`] reads it).
fn know_home(home: &Path) {
   let _ = FILES_DIR.set(home.parent().map_or_else(|| home.to_path_buf(), Path::to_path_buf));
}

/// The accounts Phoenix lists as signed in (`accounts.json`).
pub fn signed_in_accounts() -> Vec<u64> {
   #[derive(serde::Deserialize)]
   struct Account {
      id: String,
   }
   let Some(files) = FILES_DIR
      .get()
      .cloned()
      .or_else(|| phoenix_runtime::state().map(phoenix_runtime::State::files_dir))
   else {
      return Vec::new();
   };
   std::fs::read(files.join("accounts.json"))
      .ok()
      .and_then(|bytes| serde_json::from_slice::<Vec<Account>>(&bytes).ok())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|account| account.id.parse().ok())
      .collect()
}

unsafe extern "C" fn start_send_detour(
   sret: *mut c_void,
   this: *mut c_void,
   item: *mut RawWsMessage,
) -> *mut c_void {
   let installed = INSTALLED
      .get()
      .expect("start_send_detour only runs after INSTALLED is set");

   let mut dropped = false;
   // A voice frame's change and the account whose socket sends it, read
   // before the socket takes the frame's text over and applied only once it
   // accepted the frame.
   let mut voice = None;
   if !item.is_null()
      && panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: item is an owned WsMessage passed indirectly to start_send.
         let msg = unsafe { &mut *item };
         if msg.tag != WS_MESSAGE_TEXT_TAG
            || msg.payload.ptr.is_null()
            || msg.payload.len == 0
            || msg.payload.len > msg.payload.cap
            || msg.payload.len > MAX_FRAME_LEN
         {
            return;
         }
         // SAFETY: msg.payload is a valid host String for msg.payload.len bytes.
         let bytes = unsafe { slice::from_raw_parts(msg.payload.ptr, msg.payload.len) };
         let Ok(text) = str::from_utf8(bytes) else {
            return;
         };
         if !text.trim_start().starts_with('{') {
            return;
         }
         // The account this socket speaks for, never the one in front: an
         // account's socket may send after another came in front.
         let account = socket_account(this.addr(), text);
         let voice_of = phoenix_runtime::voice_self::wants(text).then_some(account).flatten();
         let presence_of = account;
         let voice_in = |out: &str| {
            let me = voice_of?;
            Some((phoenix_runtime::voice_self::read_sent(out)?, me))
         };
         match observe_send(text) {
            SendAction::Pass => {
               voice = voice_in(text);
               if let Some(me) = presence_of {
                  phoenix_runtime::own_presence::sent(text, me);
               }
            },
            SendAction::Drop => {
               // SAFETY: msg.payload is owned by start_send and will not be forwarded.
               unsafe { free_host_vec(&mut msg.payload, installed) };
               dropped = true;
            },
            SendAction::Replace(new_json) => {
               // SAFETY: msg.payload is an owned host String.
               let replaced =
                  unsafe { replace_host_string(&mut msg.payload, new_json.as_bytes(), installed) };
               // What actually goes out: the original when the replacement
               // could not be installed.
               let out = if replaced { &new_json } else { text };
               voice = voice_in(out);
               if let Some(me) = presence_of {
                  phoenix_runtime::own_presence::sent(out, me);
               }
            },
         }
      }))
      .is_err()
   {
      log::error!("gateway send: start_send_detour panicked");
   }

   if dropped {
      if !sret.is_null() {
         // SAFETY: sret points to caller's Result<(), WsError>; writing ok_tag constructs Ok(()).
         unsafe { sret.cast::<u64>().write(installed.ok_tag) };
      }
      return sret;
   }

   // SAFETY: forwards to original SocketSink::start_send with the original or rewritten message.
   let result = unsafe { (installed.start_send)(sret, this, item) };
   if let Some((sent, me)) = voice {
      // SAFETY: start_send wrote its Result<(), WsError> to sret, whose
      // first word is ok_tag for Ok(()) and anything else for an error.
      let accepted = !sret.is_null() && unsafe { sret.cast::<u64>().read() } == installed.ok_tag;
      if accepted
         && panic::catch_unwind(AssertUnwindSafe(|| phoenix_runtime::voice_self::took(sent, me)))
            .is_err()
      {
         log::error!("gateway send: keeping a sent voice frame panicked");
      }
   }
   result
}

unsafe fn free_host_vec(vec: &mut RawVec, installed: &Installed) {
   if vec.cap > 0
      && !vec.ptr.is_null()
      && let Some(dealloc) = installed.host_dealloc
   {
      // SAFETY: buffer came from host's global allocator with align 1.
      unsafe { dealloc(vec.ptr, vec.cap, 1) };
   }
   vec.cap = 0;
   vec.ptr = ptr::null_mut();
   vec.len = 0;
}

/// Puts `new_bytes` in the host string; false when it could not, and the
/// original goes out.
unsafe fn replace_host_string(vec: &mut RawVec, new_bytes: &[u8], installed: &Installed) -> bool {
   if new_bytes.len() <= vec.cap && !vec.ptr.is_null() {
      // SAFETY: existing host allocation has enough capacity.
      unsafe { ptr::copy_nonoverlapping(new_bytes.as_ptr(), vec.ptr, new_bytes.len()) };
      vec.len = new_bytes.len();
      return true;
   }
   let (Some(alloc), Some(dealloc)) = (installed.host_alloc, installed.host_dealloc) else {
      log::warn!("gateway.onSend: cannot grow outgoing payload without host allocator");
      return false;
   };
   let new_len = new_bytes.len();
   // SAFETY: host __rust_alloc(new_len, 1).
   let new_ptr = unsafe { alloc(new_len, 1) };
   if new_ptr.is_null() {
      return false;
   }
   // SAFETY: freshly allocated buffer of new_len bytes.
   unsafe { ptr::copy_nonoverlapping(new_bytes.as_ptr(), new_ptr, new_len) };
   if vec.cap > 0 && !vec.ptr.is_null() {
      // SAFETY: frees old host buffer with matching align 1.
      unsafe { dealloc(vec.ptr, vec.cap, 1) };
   }
   vec.cap = new_len;
   vec.ptr = new_ptr;
   vec.len = new_len;
   true
}

#[cfg(test)]
mod tests {
   use std::sync::atomic::{
      AtomicBool,
      Ordering,
   };

   use super::*;

   #[test]
   fn voice_frames_count_for_their_own_socket() {
      let sockets = Mutex::new(VecDeque::new());
      let named = |credential: &str| {
         match credential {
            "made-up-a" => Some(11),
            "made-up-b" => Some(12),
            _ => None,
         }
      };
      let (a, b) = (0x1000, 0x2000);
      let identify = r#"{"op":2,"d":{"token":"made-up-a","properties":{}}}"#;
      assert_eq!(socket_account_in(&sockets, a, identify, named), Some(11));
      let resume = r#"{"op":6,"d":{"token":"made-up-b","session_id":"s","seq":1}}"#;
      assert_eq!(socket_account_in(&sockets, b, resume, named), Some(12));
      // A's Stream Watch, Stream Delete and Voice State Update stay A's,
      // whoever is in front when its socket sends them.
      let watch = r#"{"op":20,"d":{"stream_key":"call:1:2"}}"#;
      assert_eq!(socket_account_in(&sockets, a, watch, named), Some(11));
      let ended = r#"{"op":19,"d":{"stream_key":"call:1:11"}}"#;
      assert_eq!(socket_account_in(&sockets, a, ended, named), Some(11));
      assert_eq!(socket_account_in(&sockets, b, ended, named), Some(12));
      let left = r#"{"op":4,"d":{"channel_id":null,"guild_id":null}}"#;
      assert_eq!(socket_account_in(&sockets, a, left, named), Some(11));
      // A socket never told counts for no one, and a heartbeat for nobody.
      assert_eq!(socket_account_in(&sockets, 0x3000, watch, named), None);
      assert_eq!(socket_account_in(&sockets, a, r#"{"op":1,"d":5}"#, named), None);
      // An Identify no signed-in account's credential matches forgets it.
      let stranger = r#"{"op":2,"d":{"token":"made-up-c"}}"#;
      assert_eq!(socket_account_in(&sockets, a, stranger, named), None);
      assert_eq!(socket_account_in(&sockets, a, watch, named), None);
   }

   #[test]
   fn a_new_session_carries_no_watches() {
      use phoenix_runtime::voice_self;
      let sockets = Mutex::new(VecDeque::new());
      let me = 900_000_000_000_001_101;
      let named = |credential: &str| (credential == "made-up-d").then_some(me);
      let key = "guild:900000000000001102:900000000000001103:900000000000001104";
      let watch = r#"{"op":20,"d":{"stream_key":"guild:900000000000001102:900000000000001103:900000000000001104"}}"#;
      let identify = r#"{"op":2,"d":{"token":"made-up-d","properties":{}}}"#;
      let resume = |session: &str| format!(r#"{{"op":6,"d":{{"token":"made-up-d","session_id":"{session}","seq":9}}}}"#);
      assert_eq!(socket_account_in(&sockets, 0x4000, identify, named), Some(me));
      voice_self::sent(r#"{"op":4,"d":{"guild_id":"900000000000001102","channel_id":"900000000000001103"}}"#, me);
      voice_self::dispatch(
         r#"{"user_id":"900000000000001104","channel_id":"900000000000001103","guild_id":"900000000000001102","self_stream":true}"#,
      );
      voice_self::sent(watch, me);
      assert!(voice_self::watching(me, key));
      // The socket dies without a Stream Delete and the account identifies
      // again, in the same call with the streamer live.
      assert_eq!(socket_account_in(&sockets, 0x4100, identify, named), Some(me));
      assert!(!voice_self::watching(me, key), "a new session's repeat needs its own Stream Watch");
      // Resuming the session its Identify started keeps the watch, and so
      // does that session again.
      voice_self::sent(watch, me);
      assert_eq!(socket_account_in(&sockets, 0x4200, &resume("made-up-s1"), named), Some(me));
      assert!(voice_self::watching(me, key));
      assert_eq!(socket_account_in(&sockets, 0x4300, &resume("made-up-s1"), named), Some(me));
      assert!(voice_self::watching(me, key));
      // Another session's Resume does not.
      assert_eq!(socket_account_in(&sockets, 0x4400, &resume("made-up-s2"), named), Some(me));
      assert!(!voice_self::watching(me, key));
   }

   #[test]
   fn an_early_identify_finds_its_account() {
      // The send hook is installed before the runtime starts: Phoenix's
      // accounts are read from the home it was installed with.
      let files = std::env::temp_dir().join(format!("sunbird-port101321-r3fix2-{}", std::process::id()));
      std::fs::create_dir_all(files.join("sunbird")).unwrap();
      std::fs::write(files.join("accounts.json"), r#"[{"id":"900000000000001201"}]"#).unwrap();
      assert!(phoenix_runtime::state().is_none());
      know_home(&files.join("sunbird"));
      let accounts = signed_in_accounts();
      std::fs::remove_dir_all(&files).unwrap();
      assert_eq!(accounts, [900_000_000_000_001_201]);
   }

   #[test]
   fn another_accounts_reconnects_keep_a_socket() {
      let sockets = Mutex::new(VecDeque::new());
      let named = |credential: &str| {
         match credential {
            "made-up-a" => Some(21),
            "made-up-b" => Some(22),
            _ => None,
         }
      };
      let watch = r#"{"op":20,"d":{"stream_key":"call:1:2"}}"#;
      assert_eq!(socket_account_in(&sockets, 0x1000, r#"{"op":2,"d":{"token":"made-up-a"}}"#, named), Some(21));
      // B reconnects at 16 new sockets while A stays connected.
      for at in 1..=16 {
         let resume = r#"{"op":6,"d":{"token":"made-up-b","session_id":"s","seq":1}}"#;
         assert_eq!(socket_account_in(&sockets, 0x2000 + at, resume, named), Some(22));
      }
      assert_eq!(socket_account_in(&sockets, 0x1000, watch, named), Some(21), "A's socket is still A's");
      // B's newest socket is B's; the sockets it replaced are retired.
      assert_eq!(socket_account_in(&sockets, 0x2010, watch, named), Some(22));
      assert_eq!(socket_account_in(&sockets, 0x2001, watch, named), None);
      assert_eq!(sockets.lock().unwrap().len(), 2);
   }

   /// `start_send`'s `Ok(())` for [`sink`].
   const OK: u64 = u64::MAX - 1;
   /// Whether [`sink`] accepts the frame.
   static ACCEPT: AtomicBool = AtomicBool::new(false);

   /// A socket's `start_send`: it takes the frame over and accepts it, or
   /// fails as a closing socket does, as [`ACCEPT`] says.
   unsafe extern "C" fn sink(sret: *mut c_void, _this: *mut c_void, item: *mut RawWsMessage) -> *mut c_void {
      // SAFETY: [`send`]'s frame, the parts of a `Vec` it gave up.
      let message = unsafe { item.read() };
      // SAFETY: as above.
      drop(unsafe { Vec::from_raw_parts(message.payload.ptr, message.payload.len, message.payload.cap) });
      let tag = if ACCEPT.load(Ordering::SeqCst) { OK } else { 0 };
      // SAFETY: [`send`]'s result word.
      unsafe { sret.cast::<u64>().write(tag) };
      sret
   }

   /// Sends `frame` through the send hook on the socket at `at`; the word
   /// `start_send` answered.
   fn send(at: usize, frame: &str) -> u64 {
      INSTALLED.get_or_init(|| {
         Installed {
            start_send:   sink,
            ok_tag:       OK,
            host_alloc:   None,
            host_dealloc: None,
         }
      });
      let mut bytes = std::mem::ManuallyDrop::new(frame.as_bytes().to_vec());
      let mut message = RawWsMessage {
         tag:     WS_MESSAGE_TEXT_TAG,
         payload: RawVec {
            cap: bytes.capacity(),
            ptr: bytes.as_mut_ptr(),
            len: bytes.len(),
         },
      };
      let mut result = 0_u64;
      // SAFETY: an owned text frame and a result word, as the gateway passes
      // them; `sink` takes the frame over.
      unsafe {
         start_send_detour(
            (&raw mut result).cast(),
            ptr::without_provenance_mut(at),
            &raw mut message,
         );
      }
      result
   }

   #[test]
   fn a_stream_watch_counts_once_the_socket_took_it() {
      let (at, me) = (0x7000, 900_000_000_000_001_001);
      let key = "call:900000000000001002:900000000000001003";
      let frame = r#"{"op":20,"d":{"stream_key":"call:900000000000001002:900000000000001003"}}"#;
      SOCKET_ACCOUNTS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push_back((at, me));
      let expected = phoenix_runtime::voice_self::expect_watch(me, key);
      expected.starting().mark();
      // The socket is closing: start_send fails, so nothing went out.
      ACCEPT.store(false, Ordering::SeqCst);
      assert_ne!(send(at, frame), OK);
      assert!(!expected.wait(Instant::now()), "seen before the socket accepted it");
      // Accepted: it counts, for the socket's own account (nobody is in
      // front in a test).
      ACCEPT.store(true, Ordering::SeqCst);
      assert_eq!(send(at, frame), OK);
      assert!(expected.wait(Instant::now()));
   }
}

