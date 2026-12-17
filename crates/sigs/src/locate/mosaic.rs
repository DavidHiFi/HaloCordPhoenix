//! The layout of several pictures in one message, which the `no-mosaic` tweak
//! takes apart.
//!
//! `layout(ratios: &[f32], max_width: f32) -> Vec<Row>` turns the pictures'
//! width-to-height ratios into rows of columns. It has a case for each count
//! up to four and puts the rest in rows of three, and a row with one tall
//! picture beside two is 350 px high.
//!
//! The hook point was found by Equicord 2: the layout runs at most two calls
//! below the message media renderers, which draw `clip-message-notice`.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Op,
      Reg,
      Value,
   },
};

const NOTICE: &[u8] = b"clip-message-notice";
/// The picture count's register on entry, `r8`.
const COUNT_ARG: Reg = 8;
/// The most pictures with a case of their own.
const CASES: u64 = 4;
/// The bits of 350.0, a three-picture row's height.
const TALL_ROW: u64 = 0x43AF_0000;

pub fn mosaic(ix: &Index<'_>) -> Found<usize> {
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   let called = |funcs: &crate::index::Funcs<'_>| {
      let mut callees: Vec<usize> = funcs.iter().flat_map(Func::calls).collect();
      callees.sort_unstable();
      callees.dedup();
      ix.funcs(callees)
   };
   let nearest = called(&ix.literal(NOTICE));
   let deeper = called(&nearest);
   let mut found: Vec<usize> = nearest
      .into_iter()
      .chain(deeper)
      .filter(is_layout)
      .map(|func| func.start)
      .collect();
   found.sort_unstable();
   found.dedup();
   crate::only(found, "picture mosaic layout")
}

/// Whether `func` compares its count with four and makes a 350 px row.
fn is_layout(func: &Func<'_>) -> bool {
   let mut count = None;
   let mut compared = false;
   let mut tall = false;
   for step in func.steps() {
      match step.op {
         Op::Move { dst, src } if count.is_none() && src == COUNT_ARG => count = Some(dst),
         Op::Cmp { reg, value: CASES } if Some(reg) == count => compared = true,
         Op::Store {
            value: Value::Imm(TALL_ROW),
            size: 4,
            ..
         } => tall = true,
         _ => {},
      }
   }
   compared && tall
}
