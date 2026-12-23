//! Mana's `BackdropBlurred` element: it blurs whatever the window has already
//! drawn behind its child, which the desktop's own acrylic can't.

use crate::{
   Found,
   index::{
      Index,
      Op,
   },
   one,
};

const NAME: &[u8] = b"mana_gpui::components::render_effects::BackdropBlurred";

/// Where the `ArenaBox` vtable keeps the entry that names the element's type:
/// after its drop glue, size and alignment.
const SLOTS: [usize; 5] = [0x18, 0x20, 0x28, 0x30, 0x38];

/// The opcode of a near `jmp`.
const JMP: u8 = 0xE9;

/// Bytes of the drawable GPUI keeps the element in, which has
/// [`ELEMENT`] bytes of element and the draw phase after them. Another size
/// means the fields moved.
const DRAWABLE: usize = 120;

/// Bytes of the element: its child, four corner radii, the blur radius, and
/// two factors that are 1 in every use.
pub const ELEMENT: usize = 0x40;
pub const CHILD: usize = 0;
pub const CORNERS: usize = 0x20;
pub const RADIUS: usize = 0x30;
pub const FACTORS: [usize; 2] = [0x34, 0x38];

/// `BackdropBlurred::into_any_element(sret, *mut BackdropBlurred)`.
///
/// The type's name is loaded by the panic its drawing ends in, which the
/// drawable's vtable leads to; the one function that loads the vtable boxes
/// the element.
pub fn backdrop_blur(ix: &Index<'_>) -> Found<usize> {
   const DEPTH: usize = 3;
   let mut level = ix
      .text(NAME)
      .into_iter()
      .flat_map(|hit| ix.loaders(hit..hit + 1))
      .map(|func| func.start)
      .collect::<Vec<_>>();
   if level.is_empty() {
      return Err("BackdropBlurred's name is not loaded".to_owned());
   }
   let mut boxers = Vec::new();
   for _ in 0..=DEPTH {
      // The vtable points at bare `jmp`s, which no function table lists.
      let entries = level
         .iter()
         .flat_map(|&start| {
            let jumps = ix
               .image
               .rip_refs(start..start + 1)
               .into_iter()
               .map(|(field, _)| field - 1)
               .filter(|&at| ix.image.read(at, 1) == Some(&[JMP]));
            jumps.chain([start]).collect::<Vec<_>>()
         })
         .collect::<Vec<_>>();
      for slot in entries.iter().flat_map(|&entry| ix.image.pointers_to(entry)) {
         for vtable in SLOTS.iter().filter_map(|&at| slot.checked_sub(at)) {
            if ix.image.read_usize(vtable + 8) == Some(DRAWABLE)
               && ix.image.read_usize(vtable + 16) == Some(8)
            {
               boxers.extend(ix.loaders(vtable..vtable + 1).iter().map(|func| func.start));
            }
         }
      }
      if !boxers.is_empty() {
         break;
      }
      level = ix
         .funcs(level.iter().flat_map(|&start| ix.call_sites(start)))
         .iter()
         .map(|func| func.start)
         .collect();
   }
   boxers.sort_unstable();
   boxers.dedup();
   // Boxing an element ends in a call into the arena; a function that only
   // compares the vtable has none.
   boxers.retain(|&start| {
      ix.func(start)
         .is_ok_and(|func| func.steps().iter().any(|step| matches!(step.op, Op::Call(_))))
   });
   // One function boxes into the arena of the window being drawn and calls
   // the other, which boxes into the spare arena.
   let inner = boxers
      .iter()
      .copied()
      .filter(|&start| {
         ix.funcs(ix.call_sites(start))
            .iter()
            .any(|caller| caller.start != start && boxers.contains(&caller.start))
      })
      .collect::<Vec<_>>();
   boxers.retain(|start| !inner.contains(start));
   one("BackdropBlurred::into_any_element", &boxers)
}
