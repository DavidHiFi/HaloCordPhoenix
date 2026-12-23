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
      Op,
   },
};

/// `kind` of a batch of backdrop blurs.
pub const KIND: usize = 9;
/// Where the scene keeps the blurs' pointer, and their count after it.
pub const BLURS: usize = 0x840;
/// Bytes of one blur.
pub const BLUR: usize = 0x5C;
/// The `u32` index of the blurred copy a blur is painted from.
pub const COPY: usize = 4;
/// The byte that makes a blur erase what is under it and paint nothing.
pub const CLEAR: usize = 0x58;
/// Where the renderer keeps the blurred copies' pointer, and their count after
/// it.
pub const COPIES: usize = 0x380;
/// Bytes of one copy, whose leading `u32` is [`READY`] once it can be drawn.
pub const COPY_SIZE: usize = 32;
pub const READY: u32 = 1;

/// `draw(renderer, &scene, &(kind, start, end)) -> Option<Box<Error>>`, for the
/// batches of opacity groups and of backdrop blurs.
///
/// For blurs it reads nothing of the scene but their pointer and count.
pub fn blur_draw(ix: &Index<'_>) -> Found<usize> {
   let draw = ix
      .source("directx_renderer/discord_render_effects.rs")
      .filter(|func| reads_blurs(ix, func))
      .one("backdrop blur draw")?;
   Ok(draw.start)
}

fn reads_blurs(ix: &Index<'_>, func: &Func<'_>) -> bool {
   let steps = func.steps();
   let loads = |wanted: usize| {
      steps.iter().any(|step| {
         matches!(step.op, Op::Load { offset, size: 8, .. } if usize::try_from(offset) == Ok(wanted))
      })
   };
   let flagged = steps.iter().any(|step| {
      matches!(step.op, Op::CmpMem { offset, size: 1, value: 0, .. }
         if usize::try_from(offset) == Ok(CLEAR))
   });
   let native = steps
      .iter()
      .filter_map(|step| {
         let code = ix.image.read(step.at, usize::from(step.len))?;
         Some(Decoder::new(64, code, DecoderOptions::NONE).decode())
      })
      .collect::<Vec<_>>();
   let kind = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Cmp
         && ins.op0_register() == Register::RAX
         && holds(ins, 1, KIND as u64)
   });
   let stride = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Imul && ins.op_count() == 3 && holds(ins, 2, BLUR as u64)
   });
   let counted = native.iter().any(|ins| {
      ins.mnemonic() == Mnemonic::Cmp
         && ins.op0_kind() == OpKind::Memory
         && ins.memory_displacement64() == (COPIES + 8) as u64
   });
   let copy = native.windows(2).any(|run| {
      run[0].mnemonic() == Mnemonic::Mov
         && run[0].op1_kind() == OpKind::Memory
         && run[0].memory_displacement64() == COPY as u64
         && run[1].mnemonic() == Mnemonic::Cmp
         && run[1].op1_register().full_register() == run[0].op0_register().full_register()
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
   loads(BLURS) && loads(BLURS + 8) && loads(COPIES) && flagged && kind && stride && counted && copy && ready
}

/// Whether an operand is the immediate `value`.
fn holds(ins: &Instruction, operand: u32, value: u64) -> bool {
   ins.try_immediate(operand).is_ok_and(|found| found == value)
}
