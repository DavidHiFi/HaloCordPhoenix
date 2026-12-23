//! The card of the pop-ups Discord shows for "Copied", a saved change or an
//! error.

use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   Found,
   index::{
      Func,
      Index,
      Op,
      Value,
   },
   one,
};

/// Where the card is coloured, and what puts a blur behind an element.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ToastCard {
   /// The call that sets the card's border colour, on every kind of card.
   pub border:   usize,
   /// The call that fills the card of a success or an error.
   pub fill:     usize,
   /// The call that fills the row in the card.
   pub row:      usize,
   /// `backdrop_blur(element, radius bits) -> element`.
   pub blur:     usize,
   /// Where an element keeps the pointer to its boxed style.
   pub style:    usize,
   /// Where that box keeps the background.
   pub backdrop: usize,
}

/// Bytes of the longest one-field setter.
const SETTER: usize = 0x200;

/// The card is built by the one function under `ToastContainer` that turns a
/// theme colour into a border and then only into backgrounds.
pub fn toast_card(ix: &Index<'_>) -> Found<ToastCard> {
   let mut cards = Vec::new();
   for container in ix.literal(b"ToastContainer.module__toast").iter() {
      let mut callees = container.calls();
      callees.sort_unstable();
      callees.dedup();
      cards.extend(
         callees
            .into_iter()
            .filter_map(|callee| ix.func(callee).ok())
            .filter_map(|func| coloured(ix, &func)),
      );
   }
   cards.sort_unstable();
   cards.dedup();
   let [border, fill, row, setter] = one("toast card", &cards)?;
   let setter = ix.func(setter)?;
   let (style, backdrop) = background(&setter).ok_or("the toast card's fill is not a background")?;
   let clone = *setter.calls().first().ok_or("the toast card's fill copies nothing")?;
   let blurs = ix
      .funcs(ix.call_sites(clone))
      .iter()
      .filter(|func| func.size() < SETTER && sets_blur(func))
      .map(|func| func.start)
      .collect::<Vec<_>>();
   Ok(ToastCard {
      border,
      fill,
      row,
      blur: one("backdrop_blur", &blurs)?,
      style,
      backdrop,
   })
}

/// The border, fill and row calls of `func` and the fill's callee, when one
/// function's result goes to a setter once and then to another at least twice.
fn coloured(ix: &Index<'_>, func: &Func<'_>) -> Option<[usize; 4]> {
   let calls = func.calls_at();
   let mut found = Vec::new();
   for (at, &(_, colour)) in calls.iter().enumerate() {
      if calls[..at].iter().any(|&(_, seen)| seen == colour) {
         continue;
      }
      let after = calls
         .windows(2)
         .filter(|pair| pair[0].1 == colour)
         .map(|pair| pair[1])
         .collect::<Vec<_>>();
      if let [border, fill, row, rest @ ..] = after.as_slice()
         && border.1 != fill.1
         && fill.1 == row.1
         && rest.iter().all(|&(_, callee)| callee == fill.1)
         && ix.func(fill.1).is_ok_and(|setter| background(&setter).is_some())
      {
         found.push([border.0, fill.0, row.0, fill.1]);
      }
   }
   match found.as_slice() {
      [only] => Some(*only),
      _ => None,
   }
}

/// Where a background setter finds the boxed style, and the background in it:
/// a zeroed tag with the colour 8 bytes on.
fn background(func: &Func<'_>) -> Option<(usize, usize)> {
   const FRAME: [u8; 2] = [4, 5];
   if func.size() >= SETTER {
      return None;
   }
   let steps = func.steps();
   let (style, held) = steps.iter().find_map(|step| match step.op {
      Op::Load { reg, base, offset, size: 8 } if offset > 0x10 && !FRAME.contains(&base) => {
         Some((usize::try_from(offset).ok()?, reg))
      },
      _ => None,
   })?;
   let backdrop = steps.iter().find_map(|step| match step.op {
      Op::Store { value: Value::Imm(0), base, offset, size: 8 } if base == held => {
         usize::try_from(offset).ok()
      },
      _ => None,
   })?;
   Some((style, backdrop))
}

/// Whether `func` ends by writing `Some(radius)`, a tag of 1 and the number it
/// was given beside it.
fn sets_blur(func: &Func<'_>) -> bool {
   func.steps().windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Store { value: Value::Imm(1), base, offset, size: 4 },
            Op::Store { value: Value::Reg(_), base: same, offset: next, size: 4 },
         ) if base == same && next == offset + 4 && offset >= 0x40
      )
   })
}
