//! Shows the account's own voice state the way everyone else sees it.
//!
//! Discord draws its own row and tile from what its buttons say, so a voice
//! state a plugin rewrites on its way out never shows on them. The state last
//! sent is kept here, and Discord's own icon and speaking checks
//! ([`phoenix_sigs::locate::voice_row::voice_look`]) answer from it for the
//! account alone.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      OnceLock,
      atomic::{
         AtomicU8,
         AtomicU64,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::voice_row::VoiceLook;
use serde_json::Value;

const MUTED: u8 = 1;
const DEAFENED: u8 = 2;

/// The signed-in user the state below is about, 0 before one is sent.
static OWN: AtomicU64 = AtomicU64::new(0);
/// [`MUTED`] and [`DEAFENED`], as last sent.
static SENT: AtomicU8 = AtomicU8::new(0);

static FOUND: OnceLock<VoiceLook> = OnceLock::new();
static TILE_ICONS: OnceLock<TileIconsFn> = OnceLock::new();
static ROW_ICONS: OnceLock<RowIconsFn> = OnceLock::new();
static SPEAKING: OnceLock<SpeakingFn> = OnceLock::new();

type TileIconsFn = unsafe extern "C" fn(usize, usize, usize, u64, usize, usize) -> usize;
type RowIconsFn = unsafe extern "C" fn(*mut c_void, *const u8, usize, usize) -> *mut c_void;
type SpeakingFn = unsafe extern "C" fn(u64) -> usize;

/// How much of a voice row its icons are picked from, every byte
/// [`VoiceLook`] names among it.
const ROW: usize = 0x80;

/// A voice row's start for Discord's icon choice to read, zero past [`ROW`].
#[repr(C, align(16))]
struct Row([u8; ROW * 2]);

/// Notes the voice state in `text`, a frame Discord is about to send.
pub fn sent(text: &str) {
   let Some(state) = announced(text) else {
      return;
   };
   let own = phoenix_runtime::account::current_user().unwrap_or(0);
   let was = OWN.swap(own, Ordering::AcqRel);
   if SENT.swap(state, Ordering::AcqRel) != state || was != own {
      crate::accessories::invalidate_discord_windows();
   }
}

/// What a voice state frame says of its sender, nothing outside a channel.
fn announced(text: &str) -> Option<u8> {
   /// Voice state frames are a few hundred bytes.
   const LONGEST: usize = 4096;
   if text.len() > LONGEST || !text.contains("\"self_mute\"") {
      return None;
   }
   let frame = serde_json::from_str::<Value>(text).ok()?;
   if frame.get("op")?.as_u64()? != 4 {
      return None;
   }
   let data = frame.get("d")?;
   if data.get("channel_id").is_none_or(Value::is_null) {
      return Some(0);
   }
   let says = |key: &str, bit| {
      if data.get(key).and_then(Value::as_bool).unwrap_or(false) {
         bit
      } else {
         0
      }
   };
   Some(says("self_mute", MUTED) | says("self_deaf", DEAFENED))
}

/// Whether everyone else sees the account muted or deafened.
pub fn silent() -> bool {
   SENT.load(Ordering::Acquire) != 0
}

/// The state others see of `user`, 0 for everyone but the account.
fn seen(user: u64) -> u8 {
   if user != 0 && user == OWN.load(Ordering::Acquire) {
      SENT.load(Ordering::Acquire)
   } else {
      0
   }
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::VOICE_LOOK.get(ix) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("own voice: {err}, a changed voice state does not show on the account itself");
         return;
      },
   };
   if found.muted >= ROW || found.deafened >= ROW {
      log::warn!("own voice: the voice row outgrew its copy: {found:x?}");
      return;
   }
   let _ = FOUND.set(found);
   // SAFETY: runs before Discord's threads do, on the functions `sigs` decoded
   // with these arguments, each detour having its function's.
   unsafe {
      if let Some(orig) = crate::hook(
         image,
         found.tile_icons,
         tile_icons as *const () as usize,
         "own voice: tile icons",
      ) {
         let _ = TILE_ICONS.set(orig);
      }
      if let Some(orig) = crate::hook(
         image,
         found.row_icons,
         row_icons as *const () as usize,
         "own voice: row icons",
      ) {
         let _ = ROW_ICONS.set(orig);
      }
      if let Some(orig) = crate::hook(
         image,
         found.speaking,
         speaking as *const () as usize,
         "own voice: speaking",
      ) {
         let _ = SPEAKING.set(orig);
      }
   }
   log::info!("own voice: the account shows as others see it");
}

/// `flag`, a byte in a wider argument, also set when `bit` is in `state`.
const fn joined(flag: usize, state: u8, bit: u8) -> usize {
   if state & bit == 0 {
      flag
   } else {
      flag & !0xFF | 1
   }
}

unsafe extern "C" fn tile_icons(
   app: usize,
   in_channel: usize,
   channel: usize,
   user: u64,
   muted: usize,
   deafened: usize,
) -> usize {
   let Some(orig) = TILE_ICONS.get() else {
      return 0;
   };
   let state = seen(user);
   // SAFETY: Discord's own arguments, two of them bytes that say yes or no.
   unsafe {
      orig(
         app,
         in_channel,
         channel,
         user,
         joined(muted, state, MUTED),
         joined(deafened, state, DEAFENED),
      )
   }
}

unsafe extern "C" fn row_icons(
   out: *mut c_void,
   row: *const u8,
   locally_muted: usize,
   rest: usize,
) -> *mut c_void {
   let (Some(orig), Some(found)) = (ROW_ICONS.get(), FOUND.get()) else {
      return out;
   };
   // SAFETY: `row` is the live voice row the icons are picked for, its user at
   // the offset `sigs` decoded.
   let state = seen(unsafe { row.add(found.user).cast::<u64>().read_unaligned() });
   if state == 0 {
      // SAFETY: Discord's own arguments.
      return unsafe { orig(out, row, locally_muted, rest) };
   }
   let mut copy = Row([0; ROW * 2]);
   // SAFETY: the row holds at least `ROW` bytes, being read past its flags.
   unsafe { ptr::copy_nonoverlapping(row, copy.0.as_mut_ptr(), ROW) };
   if state & MUTED != 0 {
      copy.0[found.muted] = 1;
   }
   if state & DEAFENED != 0 {
      copy.0[found.deafened] = 1;
   }
   // SAFETY: the choice only reads the row's flags and keeps no pointer to it.
   unsafe { orig(out, copy.0.as_ptr(), locally_muted, rest) }
}

unsafe extern "C" fn speaking(user: u64) -> usize {
   let Some(orig) = SPEAKING.get() else {
      return 0;
   };
   if seen(user) != 0 {
      return 0;
   }
   // SAFETY: Discord's own argument.
   unsafe { orig(user) }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn frame(channel: &str, mute: bool, deaf: bool) -> String {
      format!(
         r#"{{"op":4,"d":{{"guild_id":"1","channel_id":{channel},"self_mute":{mute},"self_deaf":{deaf}}}}}"#
      )
   }

   #[test]
   fn a_voice_state_reads_as_others_see_it() {
      assert_eq!(announced(&frame("\"2\"", false, false)), Some(0));
      assert_eq!(announced(&frame("\"2\"", true, false)), Some(MUTED));
      assert_eq!(announced(&frame("\"2\"", true, true)), Some(MUTED | DEAFENED));
      assert_eq!(announced(&frame("null", true, true)), Some(0));
   }

   #[test]
   fn other_frames_say_nothing() {
      assert_eq!(announced(r#"{"op":3,"d":{"self_mute":true}}"#), None);
      assert_eq!(announced(r#"{"op":4,"d":{"channel_id":"2"}}"#), None);
      assert_eq!(announced("not json \"self_mute\""), None);
   }

   #[test]
   fn a_flag_only_ever_turns_on() {
      assert_eq!(joined(0xAB00, 0, MUTED), 0xAB00);
      assert_eq!(joined(0xAB00, MUTED, MUTED), 0xAB01);
      assert_eq!(joined(1, 0, DEAFENED), 1);
      assert_eq!(joined(0, MUTED, DEAFENED), 0);
   }
}
