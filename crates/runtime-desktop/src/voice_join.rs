//! Voice channel join requests for `ui.hook-voice-join-requests`.
//!
//! Hooks the functions a sidebar voice channel click reaches before Discord
//! connects. They return `()` and own nothing, so skipping one cancels the
//! join, and they carry the channel id at `arg1` from 2.0 and at `arg4` before.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::voice_join;

/// Detour slots; builds have one join function from 2.0 and two before.
const MAX_SLOTS: usize = 4;
/// Argument words each detour forwards.
const ARGS: usize = 6;

/// A join function, five or six arguments with the channel id at
/// [`CHANNEL_ARG`]. Forwarding six words to a five-argument join is safe.
type JoinFn = unsafe extern "C" fn(usize, usize, usize, usize, usize, usize);

static WASM_ACTIVE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static CHANNEL_ARG: AtomicUsize = AtomicUsize::new(1);
static ORIG_JOINS: [OnceLock<JoinFn>; MAX_SLOTS] = [const { OnceLock::new() }; MAX_SLOTS];

/// Hooks the join functions from [`crate::prepare`], before Discord's threads
/// run.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("voice_join::voice_join", || voice_join::voice_join(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("voice join: {err}");
         return;
      },
   };
   if found.channel_arg >= ARGS || found.joins.len() > MAX_SLOTS {
      log::warn!(
         "voice join: {} joins with the channel at argument {} do not fit the detours",
         found.joins.len(),
         found.channel_arg
      );
      return;
   }
   CHANNEL_ARG.store(found.channel_arg, Ordering::Relaxed);
   // Read before the hook below changes the join's opening.
   #[cfg(all(target_os = "linux", x86_desktop))]
   match crate::located::get("voice_join::join_call", || voice_join::join_call(ix, &found)) {
      Ok(call) if found.joins == [call.join] => {
         let _ = CALL.set(call);
      },
      Ok(call) => log::warn!("voice join: the saved join {:#x} is not this build's", call.join),
      Err(err) => log::warn!("voice join: plugins can't join a channel: {err}"),
   }

   let mut hooked = 0;
   for (slot, &addr) in found.joins.iter().enumerate() {
      // SAFETY: runs before Discord's threads, and each detour forwards six
      // argument words, at least as many as the join reads.
      if let Some(orig) =
         unsafe { crate::hook::<JoinFn>(image, addr, DETOURS[slot] as usize, "voice join") }
      {
         let _ = ORIG_JOINS[slot].set(orig);
         hooked += 1;
      }
   }
   if hooked != found.joins.len() {
      log::warn!(
         "voice join: hooked {hooked}/{} joins, leaving it off",
         found.joins.len()
      );
      return;
   }
   READY.store(true, Ordering::Release);
   log::info!("voice join: hooked {hooked} joins");
}

/// This build's join with the check it makes first, for [`join`].
#[cfg(all(target_os = "linux", x86_desktop))]
static CALL: OnceLock<voice_join::JoinCall> = OnceLock::new();

/// `voices(cx: &mut App)`, `store(voices)` and `in_or_joining(store,
/// channel_id) -> bool`, Rust ABI with pointer and integer arguments only,
/// which System V x86-64 passes as C does; the bool comes back in `al`.
#[cfg(all(target_os = "linux", x86_desktop))]
type VoicesFn = unsafe extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void;
#[cfg(all(target_os = "linux", x86_desktop))]
type InOrJoiningFn = unsafe extern "C" fn(*mut std::ffi::c_void, u64) -> u8;

/// What [`join`] did.
#[cfg(all(target_os = "linux", x86_desktop))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joined {
   /// Discord started joining the channel.
   Started,
   /// The account was already in that channel, or already joining it, so
   /// nothing ran: Discord would open the call in its window instead.
   AlreadyThere,
   /// Another account came in front before the UI thread took the join.
   OtherAccount,
}

/// A queued join's progress: waiting, taken by the UI thread, or given up
/// by its caller (then the UI thread skips it).
#[cfg(all(target_os = "linux", x86_desktop))]
const WAITING: u8 = 0;
#[cfg(all(target_os = "linux", x86_desktop))]
const TAKEN: u8 = 1;
#[cfg(all(target_os = "linux", x86_desktop))]
const GIVEN_UP: u8 = 2;

/// Joins voice channel `channel_id` (a server's or a DM's) as `acting`, the
/// account in front, through Discord's own join on its UI thread, the
/// function a click on the channel runs, with the window left out. That join
/// reads the window only to open a call the account is already in or
/// joining (the locator proves it reads it nowhere else), so this asks
/// Discord's own check first and then runs nothing. The UI thread runs it
/// only while `acting` is still in front, and only if this call has not given
/// up waiting (`wait`) yet. Plugins' voice join handlers are not asked: they
/// run on this same UI thread and may belong to the plugin waiting on this
/// join.
#[cfg(all(target_os = "linux", x86_desktop))]
pub fn join(acting: u64, channel_id: u64, wait: std::time::Duration) -> Result<Joined, String> {
   use std::sync::{
      Arc,
      atomic::AtomicU8,
   };

   let call = *CALL.get().ok_or("this build's voice join was not found")?;
   let channel = usize::try_from(channel_id).map_err(|_| "bad channel id")?;
   let progress = Arc::new(AtomicU8::new(WAITING));
   let (done, ran) = std::sync::mpsc::channel();
   let taken = Arc::clone(&progress);
   let task = Box::new(move |app: *mut std::ffi::c_void| {
      if taken
         .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
         .is_err()
      {
         return;
      }
      if phoenix_runtime::voice_self::front() != Some(acting) {
         let _ = done.send(Joined::OtherAccount);
         return;
      }
      // SAFETY: on the UI thread inside an App update, with the live
      // `&mut App` a listener gets. The three slots are the GOT entries the
      // join itself calls through (checked by its whole opening), resolved
      // by the dynamic loader, and are called as the join calls them.
      let busy = unsafe {
         let read = |slot: usize| std::ptr::with_exposed_provenance::<usize>(slot).read();
         let voices = std::mem::transmute::<usize, VoicesFn>(read(call.voices));
         let store = std::mem::transmute::<usize, VoicesFn>(read(call.store));
         let in_or_joining = std::mem::transmute::<usize, InOrJoiningFn>(read(call.in_or_joining));
         in_or_joining(store(voices(app)), channel_id) & 1 != 0
      };
      if !busy {
         // SAFETY: the join's own entry with its arguments: no window (its
         // check said no, so the window path never runs), the channel, both
         // flags clear as the plain sidebar click passes them, and the App.
         // The trampoline when the entry is hooked, else the entry itself.
         let join = ORIG_JOINS[0]
            .get()
            .copied()
            .unwrap_or_else(|| unsafe { std::mem::transmute::<usize, JoinFn>(call.join) });
         unsafe { join(0, channel, 0, 0, app.addr(), 0) };
      }
      let _ = done.send(if busy { Joined::AlreadyThere } else { Joined::Started });
   });
   if !crate::redraw::with_app(task) {
      return Err("Discord's window is not up yet".to_owned());
   }
   if let Ok(joined) = ran.recv_timeout(wait) {
      return Ok(joined);
   }
   if progress
      .compare_exchange(WAITING, GIVEN_UP, Ordering::AcqRel, Ordering::Acquire)
      .is_ok()
   {
      return Err("Discord's UI thread did not take the join in time; it will not run".to_owned());
   }
   // Taken meanwhile: the UI thread is running it now, briefly.
   ran.recv_timeout(std::time::Duration::from_secs(2))
      .map_err(|_| "the join is still running on Discord's UI thread".to_owned())
}

pub fn ready() -> bool {
   READY.load(Ordering::Acquire)
}

pub fn set_wasm_active(active: bool) {
   WASM_ACTIVE.store(active, Ordering::Release);
}

fn allow(channel_id: u64) -> bool {
   if !WASM_ACTIVE.load(Ordering::Acquire) {
      return true;
   }
   std::panic::catch_unwind(|| phoenix_runtime::wasm_voice_join(channel_id)).unwrap_or(true)
}

fn run_join(slot: usize, args: [usize; ARGS]) {
   let original = *ORIG_JOINS[slot].wait();
   let channel_id = args[CHANNEL_ARG.load(Ordering::Relaxed)] as u64;
   if !allow(channel_id) {
      return;
   }
   let [a0, a1, a2, a3, a4, a5] = args;
   // SAFETY: the trampoline runs the join with Phoenix's arguments.
   unsafe { original(a0, a1, a2, a3, a4, a5) }
}

macro_rules! detours {
   ($($join:ident => $slot:expr),+ $(,)?) => {
      $(
         extern "C" fn $join(a0: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize) {
            run_join($slot, [a0, a1, a2, a3, a4, a5]);
         }
      )+

      const DETOURS: [*const (); MAX_SLOTS] = [$($join as *const (),)+];
   };
}

detours! {
   join_0 => 0,
   join_1 => 1,
   join_2 => 2,
   join_3 => 3,
}
