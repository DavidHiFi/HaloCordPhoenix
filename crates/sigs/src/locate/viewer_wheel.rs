//! The media viewer's wheel listener, which the `viewer-wheel-zoom` tweak
//! makes zoom without Ctrl.
//!
//! The listener is `(self, &ScrollWheelEvent, phase, hitbox, &mut Window,
//! &mut App)`. It asks whether the delta is in pixels or lines, reads the
//! Ctrl byte of the event's modifiers, and updates the viewer by its type
//! name: Ctrl zooms around the pointer, and without it a zoomed picture pans.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Op,
      Reg,
   },
};

/// The viewer's type name, which its entity updates pass along.
const VIEWER: &[u8] = b"discord_desktop_media_viewer::view::Viewer";
/// The second argument on Windows x86-64, `rdx`.
const EVENT_ARG: Reg = 2;
/// `ScrollDelta`'s tag in a `ScrollWheelEvent`: 0 for pixels, 1 for lines.
pub const DELTA_TAG: usize = 0;
pub const DELTA_LINES: u8 = 1;
/// `Modifiers::control` in a `ScrollWheelEvent`.
pub const CONTROL: usize = 0x14;

/// The listener's entry.
pub fn viewer_wheel(ix: &Index<'_>) -> Found<usize> {
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   let mut found: Vec<usize> = ix
      .text(VIEWER)
      .into_iter()
      .flat_map(|hit| ix.loads_of(hit..hit + 1))
      .filter_map(|(site, _)| ix.function(site))
      .filter(reads_wheel)
      .map(|func| func.start)
      .collect();
   found.sort_unstable();
   found.dedup();
   crate::only(found, "media viewer wheel listener")
}

/// Whether `func` tests its event's delta tag, then reads its Ctrl byte.
fn reads_wheel(func: &Func<'_>) -> bool {
   let mut event = None;
   let mut tested = false;
   for step in func.steps() {
      match step.op {
         Op::Move { dst, src } if event.is_none() && src == EVENT_ARG => event = Some(dst),
         Op::CmpMem {
            base,
            offset: 0,
            size: 1,
            value: 0,
         } if Some(base) == event => tested = true,
         Op::Load {
            base,
            offset,
            size: 1,
            ..
         } if Some(base) == event && offset == CONTROL.cast_signed() => return tested,
         // From here on the register holds something other than the event.
         Op::Move { dst: reg, .. }
         | Op::Load { reg, .. }
         | Op::Offset { reg, .. }
         | Op::Addr { reg, .. }
         | Op::Imm { reg, .. }
            if Some(reg) == event =>
         {
            return false;
         },
         _ => {},
      }
   }
   false
}
