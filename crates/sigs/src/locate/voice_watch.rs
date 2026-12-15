//! Discord's own "watch a stream", for `watch_stream` on builds without
//! libdiscord's command layer.
//!
//! From 2.0 a Watch click runs `watch_and_leave::watch_stream(key, flag,
//! cx)`: it loads the `"watch stream"` label and, six calls down, starts the
//! `run<account_op_then<watch_and_leave::watch_stream::{{closure}}, ...>>` op
//! as the account in front; then it focuses the stream unless `flag` is set.
//! The key is a `String` (`guild:<server>:<channel>:<user>` or
//! `call:<channel>:<user>`) the function takes over: it frees it, or hands it
//! on to the focus.
//!
//! That ownership was read through by hand on 2.0.100825 and 2.0.101321
//! only. The opening and the argument count can't tell an owned `String`
//! from a borrowed `&String` (both come by pointer, with the text at +8 and
//! +0x10), and a build that borrowed it would leave the key the loader
//! allocates to no one, so the watch is found only on those two builds.

use std::collections::{
   BTreeSet,
   HashSet,
};

use crate::{
   Found,
   index::Index,
   locate::stack_arity,
};

/// Prefix of the `run<account_op_then<watch_and_leave::watch_stream::{{closure}}, ...>>`
/// type name.
const WATCH_RUN_OP: &[u8] = b"discord_desktop_voice::voice::op_runner::run<discord_desktop_voice::voice::op_runner::account_op_then<discord_desktop_voice::voice::watch_and_leave::watch_stream::{{closure}}";
/// The location string a Watch click passes.
const WATCH_LABEL: &[u8] = b"watch stream";
/// Calls between the op and the function loading the label: six on
/// 2.0.100825 and 2.0.101321.
const MAX_HOPS: usize = 8;

/// The opening of the watch on System V x86-64, in hex with `??` for a byte
/// any value matches. Arguments: `rdi` the key (`&mut String`, taken over:
/// `cap`, `ptr` at +8 and `len` at +0x10), `esi` the flag (kept in `bpl`),
/// `rdx` the `&mut App` (`r14`). Byte for byte the same on 2.0.100825 and
/// 2.0.101321. It reads no other argument register before its first call,
/// which ends any argument it could have had in one.
const WATCH_OPENING: &str = concat!(
   // push rbp, r15, r14, r12, rbx; sub rsp, 0x50
   "55 41 57 41 56 41 54 53 48 83 ec 50 ",
   // mov r14, rdx; mov ebp, esi; mov rbx, rdi
   "49 89 d6 89 f5 48 89 fb ",
   // mov rsi, [rdi+8]; mov rdx, [rdi+0x10]: the key's text
   "48 8b 77 08 48 8b 57 10 ",
   // lea rdi, [rsp+0x20]; call [rip+parse]: the key read as a stream key
   "48 8d 7c 24 20 ff 15 ?? ?? ?? ?? ",
   // mov rax, [rsp+0x20]; cmp rax, 2
   "48 8b 44 24 20 48 83 f8 02",
);

/// The GNU build IDs of the Discord executables whose watch was read through
/// and seen to take the key over: 2.0.100825, then 2.0.101321.
pub const CHECKED_BUILDS: [&str; 2] = [
   "d63169eff12bb3b2d558d431230859ba1d5391a4",
   "26e9f236452a9e7954f29fdb326c02c4d29ada31",
];

/// Whether build ID `id` (lowercase hex) is one of [`CHECKED_BUILDS`].
pub fn checked_build(id: Option<&str>) -> Result<(), String> {
   let id = id.ok_or("this Discord file has no build ID, so its watch's key ownership is unchecked")?;
   if CHECKED_BUILDS.contains(&id) {
      return Ok(());
   }
   Err(format!(
      "build {id} is not one whose watch was checked to take the key over (2.0.100825, \
       2.0.101321)"
   ))
}

/// [`WATCH_OPENING`] as bytes, `None` for `??`.
fn opening() -> Vec<Option<u8>> {
   WATCH_OPENING
      .split_ascii_whitespace()
      .map(|byte| u8::from_str_radix(byte, 16).ok())
      .collect()
}

/// Discord's own watch (System V x86-64), callable on its UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WatchStream {
   /// `watch_stream(key: String, keep_unfocused: bool, cx: &mut App)`,
   /// Rust ABI: the key by pointer, taken over.
   pub watch: usize,
}

/// The one function loading the `"watch stream"` label that reaches the
/// watch op, when it opens as [`WATCH_OPENING`] and reads no stack argument,
/// on one of [`CHECKED_BUILDS`] only.
pub fn watch_stream(ix: &Index<'_>) -> Found<WatchStream> {
   checked_build(ix.image.build_id.as_ref().map(ToString::to_string).as_deref())?;
   let labelled = ix
      .literal(WATCH_LABEL)
      .iter()
      .map(|func| func.start)
      .collect::<HashSet<_>>();
   if labelled.is_empty() {
      return Err("no function loads the \"watch stream\" label".to_owned());
   }
   let mut frontier = ix
      .literal(WATCH_RUN_OP)
      .iter()
      .copied()
      .collect::<Vec<_>>();
   if frontier.is_empty() {
      return Err("no watch_stream op in this build".to_owned());
   }
   let mut found = BTreeSet::new();
   let mut seen = HashSet::new();
   for _ in 0..MAX_HOPS {
      let mut next = Vec::new();
      for func in &frontier {
         for caller in func.callers().iter() {
            if !seen.insert(caller.start) {
               continue;
            }
            if labelled.contains(&caller.start) {
               found.insert(caller.start);
            } else {
               next.push(*caller);
            }
         }
      }
      frontier = next;
   }
   let [watch] = found.iter().copied().collect::<Vec<_>>()[..] else {
      return Err(format!(
         "{} \"watch stream\" functions reach the watch op, expected one",
         found.len()
      ));
   };
   let opening = opening();
   let code = ix
      .image
      .read(watch, opening.len())
      .ok_or_else(|| format!("the watch at {watch:#x} is unreadable"))?;
   let matches = code
      .iter()
      .zip(&opening)
      .all(|(byte, want)| want.is_none_or(|want| *byte == want));
   if !matches {
      return Err(format!(
         "the watch at {watch:#x} does not open as 2.0.100825's and 2.0.101321's do"
      ));
   }
   let func = ix
      .function(watch)
      .ok_or_else(|| format!("no function bounds for the watch at {watch:#x}"))?;
   if let Some(arity) = stack_arity(ix, &func) {
      return Err(format!("the watch at {watch:#x} reads {arity} arguments, expected three"));
   }
   Ok(WatchStream { watch })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_opening_reads_whole() {
      let opening = opening();
      assert_eq!(opening.len(), 0x30);
      // Only the call's displacement is left open.
      let open = opening
         .iter()
         .enumerate()
         .filter(|(_, byte)| byte.is_none())
         .map(|(at, _)| at)
         .collect::<Vec<_>>();
      assert_eq!(open, [0x23, 0x24, 0x25, 0x26]);
      assert_eq!(opening[0x21..0x23], [Some(0xff), Some(0x15)]);
   }

   #[test]
   fn only_the_checked_builds_are_watched() {
      for id in CHECKED_BUILDS {
         assert_eq!(checked_build(Some(id)), Ok(()));
      }
      // The same opening on another build may borrow the key: refused.
      for other in [
         None,
         Some(""),
         Some("d63169eff12bb3b2d558d431230859ba1d5391a5"),
         Some("D63169EFF12BB3B2D558D431230859BA1D5391A4"),
         Some("26e9f236452a9e7954f29fdb326c02c4d29ada31ff"),
      ] {
         assert!(checked_build(other).is_err(), "{other:?}");
      }
   }

   #[test]
   fn the_locator_asks_the_build_first() {
      let hex = |id: &str| {
         (0..id.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&id[at..at + 2], 16).unwrap())
            .collect::<Vec<_>>()
      };
      let mut image = crate::index::test_image::image(phoenix_hook::image::Format::Elf, vec![0xC3; 0x100]);
      let found = |image: &phoenix_hook::image::Image<'_>| {
         watch_stream(&Index::new(image, crate::index::Isa::Aarch64)).unwrap_err()
      };
      assert!(found(&image).contains("no build ID"));
      image.build_id = phoenix_hook::image::BuildId::from_bytes(&hex("d63169eff12bb3b2d558d431230859ba1d5391a5"));
      assert!(found(&image).contains("not one whose watch was checked"));
      // A checked build goes on to the search itself.
      image.build_id = phoenix_hook::image::BuildId::from_bytes(&hex(CHECKED_BUILDS[1]));
      assert!(found(&image).contains("no function loads"));
   }
}
