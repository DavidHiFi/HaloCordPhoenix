//! The headings of the member list, whose left click plugins can take where
//! they name a role.
//!
//! One function draws a heading, `(id, len, &title, count, ..) -> node`, where
//! the id is a role's in digits, or a word such as `online`. Three row
//! renderers call it. One puts the node in a div and turns that into an
//! element itself. The other two return the node, and the closure that called
//! them turns it into an element with its last call.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
   },
};

/// The message that names a heading for screen readers.
const LABEL: &[u8] = b"CHANNEL_MEMBERS_A11Y_LABEL";
/// The element id of the div the first renderer puts a heading in.
const HOST: &[u8] = b"member-group-host-";
/// x86-64 `call rel32`.
const CALL_REL32: u8 = 0xE8;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MemberHeading {
   /// The entry of the function that draws a heading.
   pub draw:  usize,
   /// The `call rel32` to `into_any(out, div) -> out` on a row's div.
   pub div:   usize,
   /// Each `call rel32` to `into_any(out, node) -> out` on a row's node.
   pub nodes: Vec<usize>,
}

pub fn member_heading(ix: &Index<'_>) -> Found<MemberHeading> {
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   let hosts = loaders(ix, HOST);
   let mut found: Vec<(usize, usize)> = loaders(ix, LABEL)
      .into_iter()
      .flat_map(|draw| {
         hosts
            .iter()
            .filter(move |&&host| {
               ix.func(host)
                  .is_ok_and(|host| host.calls().contains(&draw))
            })
            .map(move |&host| (draw, host))
      })
      .collect();
   found.sort_unstable();
   found.dedup();
   let (draw, host) = crate::only(found, "member list heading")?;

   let into_any = super::gpui::gpui(ix)?.div_into_any;
   let sites = ix.func(host)?.calls_at();
   let drawn = sites.iter().position(|&(_, callee)| callee == draw);
   let div = crate::only(
      sites
         .iter()
         .skip(drawn.unwrap_or_default())
         .filter(|&&(_, callee)| callee == into_any)
         .map(|&(site, _)| site)
         .collect(),
      "member list row div",
   )?;

   let mut nodes = Vec::new();
   let mut convert = None;
   for row in ix.func(draw)?.callers().iter() {
      if row.start == host {
         continue;
      }
      let closure = row.callers().one("member list row closure")?;
      let (site, callee) = last_call(&closure, row.start)?;
      if *convert.get_or_insert(callee) != callee {
         return Err(format!("{site:#x} turns a row into an element its own way"));
      }
      nodes.push(site);
   }
   for &site in nodes.iter().chain([&div]) {
      if ix.image.read(site, 1) != Some(&[CALL_REL32][..]) {
         return Err(format!("{site:#x} is no near call"));
      }
   }
   Ok(MemberHeading { draw, div, nodes })
}

/// The last call of `closure`, which must come after the one to `row`.
fn last_call(closure: &Func<'_>, row: usize) -> Found<(usize, usize)> {
   match closure.calls_at()[..] {
      [.., last] if last.1 != row => Ok(last),
      _ => {
         Err(format!(
            "member list closure {:#x} ends with its row",
            closure.start
         ))
      },
   }
}

/// The functions that load a literal starting with `text`.
fn loaders(ix: &Index<'_>, text: &[u8]) -> Vec<usize> {
   let mut found: Vec<usize> = ix
      .text(text)
      .into_iter()
      .flat_map(|hit| ix.loads_of(hit..hit + 1))
      .filter_map(|(site, _)| ix.function(site))
      .map(|func| func.start)
      .collect();
   found.sort_unstable();
   found.dedup();
   found
}
