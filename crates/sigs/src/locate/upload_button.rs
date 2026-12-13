//! The message bar's plus button, which the `upload-button` tweak makes open
//! the file picker.
//!
//! The message bar's render names the button `ta-attach`, then hands it a
//! weak handle to its chat pane with `set(out, button, &handle)`, and pushes
//! it into a div with `child(out, div, button)`. The click handler `set`
//! stores leads through `press(&handle, window, cx)` to
//! `toggle(pane, clicks, window, cx)`, which opens the file picker for a
//! double click and the menu for a single one.

use crate::{
   Found,
   index::{
      Index,
      Isa,
      Op,
      Step,
      op,
   },
};

/// The plus button's element id.
const ID: &[u8] = b"ta-attach";
/// x86-64 `call rel32`.
const CALL_REL32: u8 = 0xE8;
/// The calls after the id, through which the button gets its handler.
const SET_WITHIN: usize = 12;
/// A `WeakEntity`, which the click handler captures.
const HANDLE: usize = 0x20;
/// The two references `press` hands its pane closure.
const CAPTURES: usize = 0x10;
/// GPUI's `Div`, which the button's parent is moved as.
const DIV: u64 = 0x88;
/// The click count `toggle` opens the file picker for.
const DOUBLE: u64 = 2;
/// Where `size`, `align` and `call` sit in a closure's vtable.
const SIZE: usize = 0x8;
const ALIGN: usize = 0x10;
const CALL: usize = 0x28;
/// The longest closure thunk, in bytes and instructions.
const THUNK_BYTES: usize = 0x40;
const THUNK_STEPS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UploadButton {
   /// The `call rel32` to `set(out, button, &handle) -> out`.
   pub set:    usize,
   /// The `call rel32` to `child(out, div, button) -> out` right after it.
   pub child:  usize,
   /// `press(&handle, window, cx)`.
   pub press:  usize,
   /// `toggle(pane, clicks, window, cx)`.
   pub toggle: usize,
}

pub fn upload_button(ix: &Index<'_>) -> Found<UploadButton> {
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   let bar = ix.func(super::composer::composer_buttons(ix)?)?;
   let steps = bar.steps();
   // The icon's wrapper shares the button's id, and no handler follows it.
   let mut found = Vec::new();
   for (id, _) in ix
      .text(ID)
      .into_iter()
      .flat_map(|hit| ix.loads_of(hit..hit + 1))
      .filter(|(site, _)| (bar.start..bar.end).contains(site))
   {
      let calls = steps
         .iter()
         .filter(|step| step.at > id)
         .filter_map(|step| {
            match step.op {
               Op::Call(callee) => Some((step.at, callee)),
               _ => None,
            }
         })
         .take(SET_WITHIN + 1)
         .collect::<Vec<_>>();
      found.extend(calls.windows(2).find_map(|pair| {
         let [(set, setter), (child, push)] = *pair else {
            return None;
         };
         let (press, toggle) = handler(ix, setter)?;
         Some((set, child, push, press, toggle))
      }));
   }
   let (set, child, push, press, toggle) = crate::only(found, "plus button click handler")?;
   if !ix
      .func(push)?
      .steps()
      .iter()
      .any(|step| matches!(step.op, Op::Imm { value: DIV, .. }))
   {
      return Err(format!("the call at {child:#x} moves no div"));
   }
   for site in [set, child] {
      if ix.image.read(site, 1) != Some(&[CALL_REL32][..]) {
         return Err(format!("{site:#x} is no near call"));
      }
   }
   Ok(UploadButton {
      set,
      child,
      press,
      toggle,
   })
}

/// The `press` and `toggle` the click handler `set` stores leads to, or `None`
/// when `set` stores no such handler.
fn handler(ix: &Index<'_>, set: usize) -> Option<(usize, usize)> {
   let click = closure_calls(ix, set, HANDLE)
      .into_iter()
      .find_map(|call| thunk_target(ix, call))?;
   ix.func(click).ok()?.calls().into_iter().find_map(|press| {
      let toggle = closure_calls(ix, press, CAPTURES)
         .into_iter()
         .find_map(|call| thunk_target(ix, call))?;
      picks_on_double(ix, toggle).then_some((press, toggle))
   })
}

/// The `call` slots of the closure vtables `func` loads whose captures are
/// `size` bytes.
fn closure_calls(ix: &Index<'_>, func: usize, size: usize) -> Vec<usize> {
   let Ok(func) = ix.func(func) else {
      return Vec::new();
   };
   func
      .loads()
      .into_iter()
      .filter(|&vtable| {
         ix.image.read_usize(vtable + SIZE) == Some(size)
            && ix.image.read_usize(vtable + ALIGN) == Some(8)
      })
      .filter_map(|vtable| ix.image.read_usize(vtable + CALL))
      .collect()
}

/// Where the thunk at `thunk` jumps once it moved its arguments. Such thunks
/// have no unwind entry, so this reads them without function bounds.
fn thunk_target(ix: &Index<'_>, thunk: usize) -> Option<usize> {
   let end = thunk + THUNK_BYTES;
   op::decode_head(ix.image, ix.isa, thunk, end, THUNK_STEPS)
      .iter()
      .take_while(|step| !matches!(step.op, Op::Call(_) | Op::Ret))
      .find_map(|step: &Step| {
         match step.op {
            Op::Jump(target) if !(thunk..end).contains(&target) => Some(target),
            _ => None,
         }
      })
}

/// Whether `toggle` compares its click count with two.
fn picks_on_double(ix: &Index<'_>, toggle: usize) -> bool {
   ix.func(toggle).is_ok_and(|func| {
      func
         .steps()
         .iter()
         .any(|step| matches!(step.op, Op::Cmp { value: DOUBLE, .. }))
   })
}
