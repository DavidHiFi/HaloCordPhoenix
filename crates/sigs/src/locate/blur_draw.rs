//! The Windows renderer's draw of the scene's backdrop blurs.

use iced_x86::{
   Decoder,
   DecoderOptions,
   Instruction,
   Mnemonic,
   OpKind,
   Register,
};

use crate::{
   Found,
   index::{
      Func,
      Index,
   },
};

/// Bytes of one blur.
pub const BLUR: usize = 0x5C;
/// The `u32` index of the blurred copy a blur is painted from.
pub const COPY: usize = 4;
/// The byte that makes a blur erase what is under it and paint nothing.
pub const CLEAR: usize = 0x58;
/// Bytes of one copy, whose leading `u32` is [`READY`] once it can be drawn.
pub const COPY_SIZE: usize = 32;
pub const READY: u32 = 1;

/// The draw and where this build keeps what it reads. The three numbers move
/// whenever Discord adds a kind of picture to its scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlurDraw {
   /// `draw(renderer, &scene, &(kind, start, end)) -> Option<Box<Error>>`, for
   /// the batches of opacity groups and of backdrop blurs.
   ///
   /// For blurs it reads nothing of the scene but their pointer and count.
   pub draw:   usize,
   /// `kind` of a batch of backdrop blurs.
   pub kind:   usize,
   /// Where the scene keeps the blurs' pointer, and their count after it.
   pub blurs:  usize,
   /// Where the renderer keeps the blurred copies' pointer, and their count
   /// after it.
   pub copies: usize,
}

pub fn blur_draw(ix: &Index<'_>) -> Found<BlurDraw> {
   let found = ix
      .source("directx_renderer/discord_render_effects.rs")
      .iter()
      .filter_map(|func| reads_blurs(ix, func))
      .collect::<Vec<_>>();
   crate::one("backdrop blur draw", &found)
}

fn reads_blurs(ix: &Index<'_>, func: &Func<'_>) -> Option<BlurDraw> {
   let native = func
      .steps()
      .iter()
      .filter_map(|step| {
         let code = ix.image.read(step.at, usize::from(step.len))?;
         let at = u64::try_from(step.at).ok()?;
         Some(Decoder::with_ip(64, code, at, DecoderOptions::NONE).decode())
      })
      .collect::<Vec<_>>();

   // cmp rax,KIND; je blurs
   let (kind, part) = native.windows(2).find_map(|run| {
      let kind = run[0].try_immediate(1).ok()?;
      (run[0].mnemonic() == Mnemonic::Cmp
         && run[0].op0_register() == Register::RAX
         && run[1].mnemonic() == Mnemonic::Je)
         .then(|| (kind, run[1].near_branch_target()))
   })?;
   let start = native.iter().position(|ins| ins.ip() == part)?;
   let native = &native[start..];

   // The scene, still in its argument register, gives up two fields only.
   let mut scene = native
      .iter()
      .take_while(|ins| ins.op0_register().full_register() != Register::RDX)
      .filter(|ins| ins.memory_base() == Register::RDX)
      .map(Instruction::memory_displacement64)
      .collect::<Vec<_>>();
   scene.sort_unstable();
   let [blurs, count] = scene[..] else {
      return None;
   };

   let stride = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Imul && ins.op_count() == 3 && holds(ins, 2, BLUR as u64)
   });
   let flagged = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Cmp
         && ins.op0_kind() == OpKind::Memory
         && ins.memory_size().size() == 1
         && ins.memory_displacement64() == CLEAR as u64
         && holds(ins, 1, 0)
   });
   // mov eax,[blur+COPY]; cmp [renderer+COPIES+8],rax
   let counted = native.windows(2).find_map(|run| {
      (run[0].mnemonic() == Mnemonic::Mov
         && run[0].op1_kind() == OpKind::Memory
         && run[0].memory_displacement64() == COPY as u64
         && run[1].mnemonic() == Mnemonic::Cmp
         && run[1].op0_kind() == OpKind::Memory
         && run[1].op1_register().full_register() == run[0].op0_register().full_register())
         .then(|| run[1].memory_displacement64())
   })?;
   let copies = counted.checked_sub(8)?;
   let loaded = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Mov
         && ins.op1_kind() == OpKind::Memory
         && ins.memory_displacement64() == copies
   });
   let ready = native.windows(2).any(|run| {
      run[0].mnemonic() == Mnemonic::Shl
         && holds(&run[0], 1, u64::from(COPY_SIZE.ilog2()))
         && run[1].mnemonic() == Mnemonic::Cmp
         && run[1].op0_kind() == OpKind::Memory
         && run[1].memory_index() != Register::None
         && run[1].memory_displacement64() == 0
         && holds(&run[1], 1, u64::from(READY))
   });
   if count != blurs + 8 || blurs % 8 != 0 || !(stride && flagged && loaded && ready) {
      return None;
   }
   Some(BlurDraw {
      draw:   func.start,
      kind:   usize::try_from(kind).ok()?,
      blurs:  usize::try_from(blurs).ok()?,
      copies: usize::try_from(copies).ok()?,
   })
}

/// Whether an operand is the immediate `value`.
fn holds(ins: &Instruction, operand: u32, value: u64) -> bool {
   ins.try_immediate(operand).is_ok_and(|found| found == value)
}
