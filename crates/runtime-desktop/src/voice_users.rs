//! Plugin decorations after the names of people in voice channels in the
//! channel list (`ui.decorate` at `voice-user`, JS
//! `phoenix.ui.addVoiceUserDecoration`), keyed by user id, on x86 desktops.
//!
//! The voice user row, found by [`rows::voice_user_row`] through its
//! `voice-user-name-box` element, adds its finished name box with
//! `Div::child`. That call is pointed at [`child_detour`], which adds the
//! decorations after the box. The island hands it the row's frame, whose slot
//! holds the user id the row's element ids carry.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::rows::{
   self,
   VoiceUserRow,
};

use crate::{
   accessories::RenderedAccessory,
   gpui,
   members::{
      MIN_SNOWFLAKE,
      VOICE,
   },
};

/// `Div::child` by value, as the row adds the name box: `(sret, div, &box)`.
type ChildFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;

static ORIG_CHILD: OnceLock<ChildFn> = OnceLock::new();
/// `[frame+ID_SLOT]` holds the row's user id.
static ID_SLOT: AtomicUsize = AtomicUsize::new(0);
/// The first rows drawn, logged once each so a check can see the hook fire.
const LOGGED_ROWS: usize = 8;
static LOGGED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static LOGGED_COUNT: AtomicUsize = AtomicUsize::new(0);
/// The box spaces nothing after the name, so decorations add their own.
const LEAD: f32 = 4.0;

/// Locates the voice user row and hooks its call adding the name box, from
/// `DllMain`.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   if !gpui::supports_accessories() {
      log::warn!("desktop voice users: GPUI text/push primitives unavailable, skipping");
      return;
   }
   // Without it, decorations show their text instead of icons.
   gpui::locate_svg(ix);
   let row = match crate::located::get("rows::voice_user_row", || rows::voice_user_row(ix)) {
      Ok(row) => row,
      Err(err) => {
         log::warn!("desktop voice users: {err}, skipping");
         return;
      },
   };
   let VoiceUserRow {
      site,
      frame,
      id,
      pushes,
      ..
   } = row;
   let Some(target) = callee_at(image, site) else {
      log::warn!("desktop voice users: no call at {site:#x}, skipping");
      return;
   };
   // The detour hands what the call returns to `append_pieces` as a `Div`:
   // only a call that pushes onto a `Div`'s children through GPUI's own push
   // is `Div::child`.
   let Some((push, children)) = gpui::div_push() else {
      log::warn!("desktop voice users: GPUI's children push unknown, skipping");
      return;
   };
   if !pushes
      .iter()
      .any(|&(at, moved)| at == push && usize::try_from(moved).ok() == Some(children))
   {
      log::warn!("desktop voice users: {target:#x} is not Div::child, skipping");
      return;
   }
   ID_SLOT.store(id, Ordering::Release);
   // SAFETY: `target` is the call's own `Div::child`, stored before the call
   // can reach the detour.
   let _ = ORIG_CHILD.set(unsafe { std::mem::transmute::<usize, ChildFn>(target) });
   let island = frame.island(phoenix_hook::x86::Abi::of(image).arg(3));
   // SAFETY: runs from `prepare` before Discord threads execute; the island
   // only sets the fourth argument register, which the three-argument
   // `Div::child` does not read.
   match unsafe { image.hook_call(site, &island, child_detour as *const () as usize) } {
      Ok(_) => {
         phoenix_runtime::set_voice_user_drawn();
         log::info!("desktop voice users: hooked the voice user name @ {site:#x}");
      },
      Err(err) => log::warn!("desktop voice users: voice user name hook failed: {err}"),
   }
}

/// The callee of the call at `site`, before it is hooked: `call rel32`, or
/// through a pointer slot in ELF builds.
fn callee_at(image: &Image<'_>, site: usize) -> Option<usize> {
   let code = image.read(site, 6).or_else(|| image.read(site, 5))?;
   phoenix_hook::x86::call_target(image, code, site).map(|(_, callee)| callee)
}

unsafe extern "C" fn child_detour(
   out: *mut c_void,
   div: *mut c_void,
   child: *mut c_void,
   frame: *const u8,
) -> *mut c_void {
   let Some(orig) = ORIG_CHILD.get().copied() else {
      return out;
   };
   // SAFETY: forwards `Div::child`'s own arguments.
   let row = unsafe { orig(out, div, child) };
   if row.is_null() || frame.is_null() {
      return row;
   }
   // SAFETY: the island hands the voice user row's frame at this call, and
   // the locator verified `[frame+ID_SLOT]` holds the id its element ids carry,
   // written once at the row's entry.
   let user_id = unsafe {
      frame
         .add(ID_SLOT.load(Ordering::Relaxed))
         .cast::<u64>()
         .read_unaligned()
   };
   if user_id < MIN_SNOWFLAKE {
      return row;
   }
   note(user_id);
   if !VOICE.active() {
      return row;
   }
   if let Some(lines) = lines_for(user_id) {
      let _ = std::panic::catch_unwind(|| gpui::append_pieces(row, &lines, LEAD));
   }
   row
}

/// Logs the first rows drawn, each once, naming the user only as `<digits>B:<FNV-1a 32 of the
/// id's digits>` (as Phoenix's own diagnostics name people): enough to match a known id, not to
/// read one.
fn note(user_id: u64) {
   if LOGGED_COUNT.load(Ordering::Relaxed) >= LOGGED_ROWS {
      return;
   }
   let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
   if logged.len() >= LOGGED_ROWS || logged.contains(&user_id) {
      return;
   }
   logged.push(user_id);
   LOGGED_COUNT.store(logged.len(), Ordering::Relaxed);
   log::info!("desktop voice users: drew a voice row, user {}", tag(user_id));
}

/// What the voice user decorations drew for `user_id`, queueing them when
/// unknown.
fn lines_for(user_id: u64) -> Option<Vec<gpui::Piece>> {
   let lines = VOICE
      .lookup(user_id)?
      .iter()
      .filter(|item| !item.text.is_empty() || !item.icons.is_empty())
      .map(RenderedAccessory::piece)
      .collect::<Vec<_>>();
   (!lines.is_empty()).then_some(lines)
}

/// `<length>B:<FNV-1a 32 of the decimal id>`.
fn tag(user_id: u64) -> String {
   let digits = user_id.to_string();
   let hash = digits
      .bytes()
      .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
   format!("{}B:{hash:08x}", digits.len())
}

#[cfg(test)]
mod tests {
   #[test]
   fn tags_without_the_id() {
      assert_eq!(super::tag(1_234_567_890_123_456_789), "19B:e58b0eff");
   }
}
