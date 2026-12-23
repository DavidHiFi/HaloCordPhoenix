//! The pop-ups Discord shows over a chat, a call and its apps, which all share
//! one row.

use crate::{
   Found,
   index::Index,
   one,
};

/// `pill_outline(sret, *mut Div, Rc<outlines>)`: moves the pill of a pop-up
/// through, with a child that adds its outline to the list the solid shape
/// behind the pop-ups is painted from.
///
/// The row calls a twin of it first, for the round badge on the pill's corner.
/// The two differ only in the child they build.
pub fn pill_outline(ix: &Index<'_>) -> Found<usize> {
   let row = ix.literal(b"chat_toasts:row").one("chat_toasts:row")?;
   let once = row
      .calls_at()
      .into_iter()
      .filter(|&(site, callee)| ix.call_sites(callee) == [site])
      .filter_map(|(_, callee)| ix.func(callee).ok())
      .map(|func| (func.start, func.calls()))
      .filter(|(_, calls)| calls.len() > 2)
      .collect::<Vec<_>>();
   let mut pills = Vec::new();
   for (at, (_, badge)) in once.iter().enumerate() {
      for (start, pill) in &once[at + 1..] {
         if badge[0] != pill[0] && badge[1..] == pill[1..] {
            pills.push(*start);
         }
      }
   }
   one("chat pop-up outline", &pills)
}
