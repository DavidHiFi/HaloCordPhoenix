//! The voice connected panel above the user area, which the runtime restyles
//! after Discord draws it.
//!
//! One render builds the whole panel: its header with the ping chip and the
//! noise suppression and disconnect buttons, then the camera, stream,
//! activities and soundboard buttons. It names them `rtc-camera`,
//! `rtc-stream` and `rtc-soundboard`, and the helpers it calls name the rest.
//! Most of those names reach the `Div` through `Div::id::<ElementId>`, the
//! other monomorph of the `Div::id` the modal locator finds, which takes the
//! built id by reference instead of a string and length.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Op,
   },
};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct VoicePanel {
   /// The panel render, which takes four arguments.
   pub render:     usize,
   /// `Div::id::<ElementId>(out, div, &ElementId)`.
   pub element_id: usize,
}

pub fn voice_panel(ix: &Index<'_>) -> Found<VoicePanel> {
   let render = ix
      .literal(b"rtc-camera")
      .and(&ix.literal(b"rtc-stream"))
      .and(&ix.literal(b"rtc-soundboard"))
      .one("voice panel render")?;
   Ok(VoicePanel {
      render:     render.start,
      element_id: element_id(ix, super::modal::div_id(ix)?)?,
   })
}

/// The `Div::id` that makes the same three calls as the string one at
/// `by_str` (the `Interactivity` accessor, the old id's drop and the move of
/// the `Div` into the return slot) and is not it. Few functions call that
/// drop, so its callers are the candidates. Other monomorphs share the calls
/// but build the id from a smaller value; this one copies a whole `ElementId`.
fn element_id(ix: &Index<'_>, by_str: usize) -> Found<usize> {
   const WHAT: &str = "Div::id::<ElementId>";
   let calls = ix.func(by_str)?.calls();
   let [_, drop, _] = calls[..] else {
      return Err(format!(
         "Div::id at {by_str:#x} makes {} calls, not 3",
         calls.len()
      ));
   };
   let same = ix
      .func(drop)?
      .callers()
      .filter(|func| func.start != by_str && func.calls() == calls);
   if let Ok(only) = same.one(WHAT) {
      return Ok(only.start);
   }
   same
      .filter(|func| takes_whole_id(ix, func))
      .one(WHAT)
      .map(|func| func.start)
}

/// Whether `func` reads the last word of an `ElementId` straight from its id
/// argument, the one after the `Div`.
fn takes_whole_id(ix: &Index<'_>, func: &Func<'_>) -> bool {
   const LAST_WORD: isize = 0x20;
   let id = ix.isa.slot_arg(1);
   func
      .steps()
      .iter()
      .take_while(|step| !matches!(step.op, Op::Call(_)))
      .any(|step| {
         matches!(step.op, Op::Load { base, offset: LAST_WORD, size: 8, .. } if Some(base) == id)
      })
}
