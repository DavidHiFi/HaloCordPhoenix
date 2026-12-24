//! Keeps the channel list where it is unless you asked to go somewhere.
//!
//! Discord scrolls the selected channel into view by itself: when a server
//! opens, when you join a call from anywhere, and as people come and go. For a
//! voice channel it fits everyone in it too, so a full one runs the list to the
//! end of its people. In a server just opened the list has no height yet, so
//! the same sum puts the target past the end and the list lands at the bottom.
//!
//! So Discord's scroll goes ahead only when a key just moved between channels,
//! or for a short nudge when you just clicked a row cut off at the list's edge.
//! Each key or click pays for one scroll, and an unmeasured list never moves.
//!
//! The same scroll routine also moves other lists, so every direct call of it is
//! watched and anything whose element is not `channel-list-scroll` goes straight
//! through. A held channel list is scrolled to where it already is, which settles
//! the call, rather than skipped: a skipped call comes back through another site.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::channel::{
   self,
   ChannelReveal,
};

type ScrollFn =
   unsafe extern "C" fn(*mut c_void, *const *const u8, f64, *mut c_void, *mut c_void);

/// How long after a key or click its scroll may still come.
const ASKED: Duration = Duration::from_millis(1_500);
/// How long the quick switcher may stay open before Enter picks from it.
const SWITCHER: Duration = Duration::from_secs(30);
/// The furthest a click in the list may move it, in pixels: about two rows.
const NUDGE: f64 = 80.0;
/// The element this hold is for. Other callers of the same routine name something else.
const LIST_NAME: &[u8] = b"channel-list-scroll";
/// A `call rel32`.
const CALL: u8 = 0xE8;
const CALL_LEN: usize = 5;
/// Past this many matches the scan is reading bytes that are not calls.
const TOO_MANY_CALLS: usize = 16;

/// What the last input in the window asked of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
   /// A click at `x, y`, in window pixels.
   Click(f32, f32),
   /// The quick switcher opened.
   Switcher,
   /// A key moved to another channel.
   Go,
}

/// A key press that matters to the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
   /// Up or down with Alt held, which steps through channels.
   Step,
   /// Ctrl+K, the quick switcher.
   Switcher,
   Enter,
   Escape,
}

static REVEAL: OnceLock<ChannelReveal> = OnceLock::new();
static LAST: Mutex<Option<(Instant, Ask)>> = Mutex::new(None);

/// A click or wheel turn landed at `x, y`, in window pixels.
pub fn touched(x: f32, y: f32, wheel: bool) {
   *LAST.lock().unwrap_or_else(PoisonError::into_inner) =
      (!wheel).then(|| (Instant::now(), Ask::Click(x, y)));
}

/// A key that matters to the list went down.
pub fn keyed(key: Key) {
   let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
   let open = last.map(|(when, ask)| (when.elapsed(), ask));
   *last = after_key(key, open).map(|ask| (Instant::now(), ask));
}

/// What `key` asks for, given the last ask and how long ago it was.
fn after_key(key: Key, last: Option<(Duration, Ask)>) -> Option<Ask> {
   match key {
      Key::Step => Some(Ask::Go),
      Key::Switcher => Some(Ask::Switcher),
      // Enter anywhere else sends a message.
      Key::Enter => {
         matches!(last, Some((ago, Ask::Switcher)) if ago < SWITCHER).then_some(Ask::Go)
      },
      Key::Escape => None,
   }
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("channel::channel_reveal", || channel::channel_reveal(ix))
   {
      Ok(found) => found,
      Err(err) => {
         log::warn!("channel hold: {err}");
         return;
      },
   };
   let _ = REVEAL.set(found);
   let mut sites = direct_calls(image, found.scroll);
   if sites.is_empty() {
      log::warn!("channel hold: no other calls, or too many to trust");
   }
   if !sites.contains(&found.site) {
      sites.push(found.site);
   }
   let mut hooked = 0;
   for &site in &sites {
      // SAFETY: each site is a direct call of the routine the locator named, and
      // this runs before Discord draws. The detour forwards every call that is
      // not the channel list.
      match unsafe { image.hook_call(site, &[], scroll as *const () as usize) } {
         Ok(_) => hooked += 1,
         Err(err) => log::warn!("channel hold: {err}"),
      }
   }
   log::info!("channel hold: installed at {hooked} of {} calls", sites.len());
}

/// Every direct `call rel32` of `target` in executable code. Empty when there are
/// none, or more than [`TOO_MANY_CALLS`], which means the bytes are not calls.
fn direct_calls(image: &Image<'_>, target: usize) -> Vec<usize> {
   let mut sites = Vec::new();
   for segment in image.segments.iter().filter(|segment| segment.executable) {
      let bytes = segment.bytes.as_ref();
      let mut at = 0;
      while let Some(found) = bytes[at..].iter().position(|&byte| byte == CALL) {
         at += found;
         let Some(raw) = bytes.get(at + 1..at + CALL_LEN) else {
            break;
         };
         let Ok(raw) = raw.try_into() else {
            break;
         };
         let site = segment.addr + at;
         if (site + CALL_LEN).checked_add_signed(i32::from_le_bytes(raw) as isize) == Some(target) {
            sites.push(site);
            if sites.len() > TOO_MANY_CALLS {
               return Vec::new();
            }
         }
         at += 1;
      }
   }
   sites
}

/// Whether `len` bytes of `text` are the channel list's element name.
fn names_the_list(len: u64, text: &[u8]) -> bool {
   u64::try_from(LIST_NAME.len()).ok() == Some(len) && text == LIST_NAME
}

/// The element id at `id` names the channel list. Its name pointer sits at
/// `+0x18` and its length at `+0x20`, which is what the scroll routine itself reads.
///
/// # Safety
///
/// `id` is the element struct a caller of that routine just built, or null.
unsafe fn is_channel_list(id: *mut c_void) -> bool {
   if id.is_null() {
      return false;
   }
   // SAFETY: the caller guarantees the struct, and the length is checked before the name is read.
   unsafe {
      let base = id.cast::<u8>();
      let len = base.add(0x20).cast::<u64>().read_unaligned();
      if u64::try_from(LIST_NAME.len()).ok() != Some(len) {
         return false;
      }
      let text = base.add(0x18).cast::<*const u8>().read_unaligned();
      if text.is_null() {
         return false;
      }
      names_the_list(len, std::slice::from_raw_parts(text, LIST_NAME.len()))
   }
}

/// Whether to drop a scroll from `current` to `target` in a list at `bounds`,
/// `x, y, width, height`, given the last ask and how long ago it was.
fn holds(bounds: [f32; 4], current: f64, target: f64, last: Option<(Duration, Ask)>) -> bool {
   let [x, y, width, height] = bounds;
   if !bounds.iter().all(|side| side.is_finite()) || width <= 0.0 || height <= 0.0 {
      return true;
   }
   match last {
      Some((ago, Ask::Go)) => ago >= ASKED,
      Some((ago, Ask::Click(px, py))) => {
         let inside = (x..x + width).contains(&px) && (y..y + height).contains(&py);
         let short = (target - current).abs() <= NUDGE;
         !(inside && short && ago < ASKED)
      },
      Some((_, Ask::Switcher)) | None => true,
   }
}

unsafe extern "C" fn scroll(
   id: *mut c_void,
   handle: *const *const u8,
   target: f64,
   window: *mut c_void,
   app: *mut c_void,
) {
   let found = REVEAL.wait();
   // SAFETY: `found.scroll` is the routine every hooked call was going to, so
   // calling it does not come back through those calls.
   let run = |target: f64| {
      // SAFETY: `found.scroll` is the real routine, so this does not re-enter the hooked calls.
      unsafe {
         std::mem::transmute::<usize, ScrollFn>(found.scroll)(id, handle, target, window, app);
      }
   };
   // SAFETY: `id` is the element struct this call was given.
   if !unsafe { is_channel_list(id) } {
      run(target);
      return;
   }
   // SAFETY: the native routine read both fields through this handle just
   // before this call, on this thread. A null handle is not that routine's
   // list, so the scroll goes ahead unchanged.
   if handle.is_null() {
      run(target);
      return;
   }
   let list = unsafe { *handle };
   if list.is_null() {
      run(target);
      return;
   }
   let (current, bounds) = unsafe {
      (
         list.add(found.offset).cast::<f64>().read_unaligned(),
         list.add(found.bounds).cast::<[f32; 4]>().read_unaligned(),
      )
   };
   let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
   let asked = last.map(|(when, ask)| (when.elapsed(), ask));
   let held = holds(bounds, current, target, asked);
   if !held {
      *last = None;
   }
   drop(last);
   if held || (target - current).abs() > NUDGE {
      log::info!(
         "channel hold: {} at {current:.0}, Discord wanted {target:.0}, list {:.0} high",
         if held { "kept the list" } else { "let the list go" },
         bounds[3]
      );
   }
   let measured =
      bounds.iter().all(|side| side.is_finite()) && bounds[2] > 0.0 && bounds[3] > 0.0;
   // An unmeasured list has no place to keep, and moving it is what lands it
   // at the bottom. A measured one is sent to where it already is.
   if held && (!measured || !current.is_finite()) {
      return;
   }
   run(if held { current } else { target });
}

#[cfg(test)]
mod tests {
   use std::time::Duration;

   use super::{
      Ask,
      Key,
      after_key,
      holds,
      names_the_list,
   };

   const LIST: [f32; 4] = [72.0, 100.0, 240.0, 800.0];
   const NOW: Duration = Duration::from_millis(200);
   const LATER: Duration = Duration::from_secs(8);
   const ROW: Ask = Ask::Click(150.0, 400.0);
   const ELSEWHERE: Ask = Ask::Click(600.0, 400.0);

   #[test]
   fn only_the_channel_list_is_held() {
      assert!(names_the_list(19, b"channel-list-scroll"));
      assert!(!names_the_list(18, b"channel-list-scroll"));
      assert!(!names_the_list(19, b"channel-list-scrolx"));
      assert!(!names_the_list(13, b"rd_picker.svg"));
   }

   #[test]
   fn a_server_just_opened_does_not_run_to_the_bottom() {
      for bounds in [[0.0; 4], [f32::NAN; 4], [72.0, 100.0, 240.0, 0.0]] {
         for last in [None, Some((NOW, ELSEWHERE)), Some((NOW, ROW)), Some((NOW, Ask::Go))] {
            assert!(holds(bounds, 0.0, 9000.0, last));
         }
      }
   }

   #[test]
   fn joining_or_muting_from_outside_the_list_leaves_it_still() {
      assert!(holds(LIST, 900.0, 9000.0, Some((NOW, ELSEWHERE))));
      assert!(holds(LIST, 900.0, 9000.0, Some((NOW, Ask::Click(150.0, 950.0)))));
      assert!(holds(LIST, 900.0, 960.0, Some((NOW, ELSEWHERE))));
   }

   #[test]
   fn joining_a_full_channel_in_the_list_leaves_it_still() {
      assert!(holds(LIST, 900.0, 9000.0, Some((NOW, ROW))));
      assert!(holds(LIST, 9000.0, 900.0, Some((NOW, ROW))));
      assert!(holds(LIST, 900.0, 1200.0, Some((NOW, ROW))));
   }

   #[test]
   fn people_coming_and_going_never_creep_the_list_along() {
      assert!(holds(LIST, 900.0, 940.0, None));
      assert!(holds(LIST, 900.0, 940.0, Some((LATER, ROW))));
      assert!(holds(LIST, 900.0, 9000.0, None));
   }

   #[test]
   fn a_clicked_row_cut_off_at_the_edge_is_nudged_in() {
      assert!(!holds(LIST, 900.0, 940.0, Some((NOW, ROW))));
   }

   #[test]
   fn a_channel_key_still_brings_the_channel_into_view() {
      assert!(!holds(LIST, 900.0, 9000.0, Some((NOW, Ask::Go))));
      assert!(holds(LIST, 900.0, 9000.0, Some((LATER, Ask::Go))));
      assert_eq!(after_key(Key::Step, None), Some(Ask::Go));
   }

   #[test]
   fn enter_goes_somewhere_only_from_the_quick_switcher() {
      assert_eq!(after_key(Key::Enter, None), None);
      assert_eq!(after_key(Key::Enter, Some((NOW, ELSEWHERE))), None);
      let open = after_key(Key::Switcher, None).map(|ask| (LATER, ask));
      assert!(holds(LIST, 900.0, 9000.0, open));
      assert_eq!(after_key(Key::Enter, open), Some(Ask::Go));
      assert_eq!(after_key(Key::Escape, open), None);
   }
}
