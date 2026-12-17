//! The colour GPUI's Windows renderer clears a window to before it draws.
//!
//! `DirectXRenderer::draw` takes whether the window's background is see-through
//! and clears to transparent black when it is and to opaque white when it is
//! not. Discord never asks for a see-through window, so anything Sunbird makes
//! translucent shows that white rather than what is behind the window.

use phoenix_hook::pattern::Pattern;

use super::{
   CodePatch,
   titlebar::WINDOWS_ONLY,
};
use crate::{
   Found,
   index::{
      Index,
      Isa,
   },
};

/// `cmp byte [rbp+transparent], 0`, `je opaque`, then `xorps xmm0, xmm0` and
/// `movaps [rbp+clear], xmm0`.
const CHOICE: Pattern =
   Pattern::new("80 BD ?? ?? ?? ?? 00 0F 84 ?? ?? ?? ?? 0F 57 C0 0F 29 85 ?? ?? ?? ??");
/// The compare's length, its immediate last.
const COMPARE: usize = 7;
/// The compare and its `je rel32`.
const TAKEN: usize = COMPARE + 6;
/// `movaps xmm0, [rip+disp32]`.
const LOAD: [u8; 3] = [0x0F, 0x28, 0x05];

/// Whether the `je` of the choice at `site` lands on a load of opaque white.
fn falls_to_white(ix: &Index<'_>, site: usize) -> bool {
   let relative = |field: usize| {
      let disp = ix.image.read_u32(field)?.cast_signed();
      (field + 4).checked_add_signed(isize::try_from(disp).ok()?)
   };
   let Some(opaque) = relative(site + TAKEN - 4) else {
      return false;
   };
   if ix.image.read(opaque, LOAD.len()) != Some(&LOAD) {
      return false;
   }
   let white = [1.0f32.to_le_bytes(); 4].concat();
   relative(opaque + LOAD.len()).and_then(|color| ix.image.read(color, 16)) == Some(&white)
}

/// Makes every window clear to transparent black, by comparing the flag with
/// 2, which a bool never holds, so the jump to white is never taken. One byte
/// is written whole wherever it sits.
pub fn see_through(ix: &Index<'_>) -> Found<CodePatch> {
   if ix.image.format != phoenix_hook::image::Format::Pe {
      return Err(WINDOWS_ONLY.to_owned());
   }
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   let sites: Vec<usize> = ix
      .image
      .scan(CHOICE)
      .into_iter()
      .filter(|&site| falls_to_white(ix, site))
      .collect();
   match sites[..] {
      [site] => CodePatch::at(ix, site + COMPARE - 1, &[2]),
      _ => Err(format!("{} window clear choices, wanted 1", sites.len())),
   }
}
