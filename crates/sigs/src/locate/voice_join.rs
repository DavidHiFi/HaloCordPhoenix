//! Voice channel join entry points for `ui.hook-voice-join-requests`.
//!
//! A sidebar voice channel click reaches one function that loads the
//! `"join voice"` label. From 2.0 that function starts the
//! `run<account_join_op_then<join_voice_channel_with>>` op itself, a few calls
//! up from the op (one more on macOS arm64), and takes the channel id as
//! `arg1`. Before 2.0 it calls a direct `join_voice_channel` function, two
//! calls up from its `account_op_async` op, which takes the channel id as
//! `arg4`. Either returns `()` and owns nothing, so returning early cancels
//! the join.

use std::collections::{
   BTreeSet,
   HashSet,
};

use crate::{
   Found,
   index::{
      Func,
      Index,
   },
   locate::stack_arity,
};

/// Prefix of the `run<account_join_op_then<join_voice_channel_with<...>>>`
/// type name, from 2.0.
const JOIN_VOICE_RUN_OP: &[u8] = b"discord_desktop_voice::voice::op_runner::run<discord_desktop_voice::voice::op_runner::account_join_op_then<discord_desktop_voice::voice::joins::join_voice_channel_with";
/// Prefix of the `account_op_async<join_voice_channel<...>>` type name, before
/// 2.0.
const JOIN_VOICE_OP: &[u8] =
   b"discord_desktop_voice::voice::op_runner::account_op_async<discord_desktop_voice::voice::joins::join_voice_channel";
/// Prefix of the `account_op_async<account_op_then<join_voice_channel<...>>>`
/// type name, before 2.0.
const JOIN_VOICE_THEN_OP: &[u8] =
   b"discord_desktop_voice::voice::op_runner::account_op_async<discord_desktop_voice::voice::op_runner::account_op_then<discord_desktop_voice::voice::joins::join_voice_channel";
/// The location string passed by user-initiated voice channel joins.
const JOIN_VOICE_LABEL: &[u8] = b"join voice";
/// Calls between the 2.0 op and the function loading the label: three on
/// Windows and Linux, four on macOS arm64.
const MAX_RUN_HOPS: usize = 4;
/// Maximum argument count forwarded by `runtime-desktop`'s join detour.
const MAX_JOIN_ARGS: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoiceJoin {
   /// Join functions taking at most six arguments, with the target channel id
   /// at `channel_arg`.
   pub joins:       Vec<usize>,
   /// Argument index of the channel id: 1 from 2.0, 4 before.
   pub channel_arg: usize,
}

/// Locates the join functions a sidebar voice channel click reaches.
pub fn voice_join(ix: &Index<'_>) -> Found<VoiceJoin> {
   let labelled = ix
      .literal(JOIN_VOICE_LABEL)
      .iter()
      .map(|func| func.start)
      .collect::<HashSet<_>>();
   if labelled.is_empty() {
      return Err("no function loads the \"join voice\" label".to_owned());
   }

   let joins = run_joins(ix, &labelled)?;
   if !joins.is_empty() {
      return Ok(VoiceJoin {
         joins,
         channel_arg: 1,
      });
   }
   let joins = async_joins(ix, &labelled)?;
   if !joins.is_empty() {
      return Ok(VoiceJoin {
         joins,
         channel_arg: 4,
      });
   }
   Err("no \"join voice\" function reaches a join_voice_channel op".to_owned())
}

/// From 2.0, the functions loading the label found by walking up from the op,
/// stopping at each one.
fn run_joins(ix: &Index<'_>, labelled: &HashSet<usize>) -> Found<Vec<usize>> {
   let mut joins = BTreeSet::new();
   let mut seen = HashSet::new();
   let mut frontier = ix
      .literal(JOIN_VOICE_RUN_OP)
      .iter()
      .copied()
      .collect::<Vec<_>>();
   for _ in 0..MAX_RUN_HOPS {
      let mut next = Vec::new();
      for func in &frontier {
         for caller in func.callers().iter() {
            if !seen.insert(caller.start) {
               continue;
            }
            if labelled.contains(&caller.start) {
               check_arity(ix, caller)?;
               joins.insert(caller.start);
            } else {
               next.push(*caller);
            }
         }
      }
      frontier = next;
   }
   Ok(joins.into_iter().collect())
}

/// Before 2.0, `op -> builder -> join`, where the join's only caller loads
/// the label.
fn async_joins(ix: &Index<'_>, labelled: &HashSet<usize>) -> Found<Vec<usize>> {
   let mut joins = BTreeSet::new();
   for op in ix
      .literal(JOIN_VOICE_OP)
      .iter()
      .chain(ix.literal(JOIN_VOICE_THEN_OP).iter())
   {
      for builder in op.callers().iter() {
         for join in builder.callers().iter() {
            let parents = join.callers();
            if !parents
               .iter()
               .any(|parent| labelled.contains(&parent.start))
            {
               continue;
            }
            if parents.len() != 1 {
               return Err(format!(
                  "voice join at {:#x} has {} callers, refusing a shared target",
                  join.start,
                  parents.len()
               ));
            }
            check_arity(ix, join)?;
            joins.insert(join.start);
         }
      }
   }
   Ok(joins.into_iter().collect())
}

fn check_arity(ix: &Index<'_>, func: &Func<'_>) -> Found<()> {
   match stack_arity(ix, func) {
      Some(arity) if arity > MAX_JOIN_ARGS => {
         Err(format!(
            "voice join at {:#x} takes {arity} arguments, expected at most {MAX_JOIN_ARGS}",
            func.start
         ))
      },
      _ => Ok(()),
   }
}

/// The opening of a 2.0 join on System V x86-64, in hex with `??` for a byte
/// any value matches. Arguments: `rdi` the window (kept in `r12`), `rsi` the
/// channel id (`rbx`), `dl` and `cl` two flags, `r8` the `&mut App` (`r14`).
/// It asks three functions through the GOT whether the account is already
/// in, or already joining, that channel (`in_or_joining(store(voices(cx)),
/// channel)`), and only then reads the window: it opens the call instead of
/// joining. A join where that answer is no never reads the window.
const JOIN_OPENING: &str = concat!(
   // push rbp, r15, r14, r13, r12, rbx; sub rsp, 0x78
   "55 41 57 41 56 41 55 41 54 53 48 83 ec 78 ",
   // mov r14, r8; mov [rsp+0xc], ecx; mov r15d, edx; mov rbx, rsi; mov r12, rdi
   "4d 89 c6 89 4c 24 0c 41 89 d7 48 89 f3 49 89 fc ",
   // 0x1e: mov rbp, [rip+voices]
   "48 8b 2d ?? ?? ?? ?? ",
   // 0x25: mov rdi, r8; call rbp; mov rdi, rbx; mov rsi, rax; call [rip+x]
   "4c 89 c7 ff d5 48 89 df 48 89 c6 ff 15 ?? ?? ?? ?? ",
   // 0x36: mov r13d, eax; mov [rsp+0x18], r15b; mov [rsp+0x19], al; mov [rsp+0x10], rbx
   "41 89 c5 44 88 7c 24 18 88 44 24 19 48 89 5c 24 10 ",
   // 0x47: mov rdi, r14; call rbp; mov rdi, rax; call [rip+store]
   "4c 89 f7 ff d5 48 89 c7 ff 15 ?? ?? ?? ?? ",
   // 0x55: mov rdi, rax; mov rsi, rbx; call [rip+in_or_joining]
   "48 89 c7 48 89 de ff 15 ?? ?? ?? ?? ",
   // 0x61: test al, al; je direct
   "84 c0 74 ?? ",
   // 0x65: lea rdi, [rsp+0x10]; mov rsi, r12; mov rdx, r14; call open_call
   "48 8d 7c 24 10 4c 89 e6 4c 89 f2 e8",
);

/// [`JOIN_OPENING`] as bytes, `None` for `??`.
fn opening() -> Vec<Option<u8>> {
   JOIN_OPENING
      .split_ascii_whitespace()
      .map(|byte| u8::from_str_radix(byte, 16).ok())
      .collect()
}
/// Where [`JOIN_OPENING`]'s three GOT loads keep their `rel32`, each with
/// the address its displacement counts from.
const VOICES_REL: (usize, usize) = (0x21, 0x25);
const STORE_REL: (usize, usize) = (0x51, 0x55);
const BUSY_REL: (usize, usize) = (0x5d, 0x61);
/// The window path's own length past the `je`, which skips exactly it.
const WINDOW_PATH: u8 = 0x15;

/// A 2.0 join (System V x86-64) a plugin can call to join a voice channel,
/// with the three slots of the check it makes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JoinCall {
   /// `join(window, channel_id, flag, flag, cx: &mut App)`.
   pub join:          usize,
   /// GOT slot of `voices(cx) -> voices`.
   pub voices:        usize,
   /// GOT slot of `store(voices) -> store`.
   pub store:         usize,
   /// GOT slot of `in_or_joining(store, channel_id) -> bool`.
   pub in_or_joining: usize,
}

/// The one 2.0 join of `found` whose opening is [`JOIN_OPENING`], with its
/// check's GOT slots. Only System V x86-64 builds have this shape. Read before
/// the join is hooked.
pub fn join_call(ix: &Index<'_>, found: &VoiceJoin) -> Found<JoinCall> {
   if found.channel_arg != 1 {
      return Err("this build's join is from before 2.0".to_owned());
   }
   let [join] = found.joins[..] else {
      return Err(format!("{} joins, expected one", found.joins.len()));
   };
   let opening = opening();
   let code = ix
      .image
      .read(join, opening.len())
      .ok_or_else(|| format!("the join at {join:#x} is unreadable"))?;
   let matches = code
      .iter()
      .zip(&opening)
      .all(|(byte, want)| want.is_none_or(|want| *byte == want));
   if !matches {
      return Err(format!("the join at {join:#x} does not open as 2.0.100825's and 2.0.101321's do"));
   }
   if code[BUSY_REL.1 + 3] != WINDOW_PATH {
      return Err(format!("the join at {join:#x} skips {:#x} bytes past its check", code[BUSY_REL.1 + 3]));
   }
   reads_no_window_after(ix, join, BUSY_REL.1 + 4 + usize::from(WINDOW_PATH))?;
   let slot = |(rel, from): (usize, usize)| {
      let disp = i32::from_le_bytes(code[rel..rel + 4].try_into().ok()?);
      (join + from).checked_add_signed(isize::try_from(disp).ok()?)
   };
   let (Some(voices), Some(store), Some(in_or_joining)) = (slot(VOICES_REL), slot(STORE_REL), slot(BUSY_REL))
   else {
      return Err("a GOT slot is out of range".to_owned());
   };
   Ok(JoinCall {
      join,
      voices,
      store,
      in_or_joining,
   })
}

/// Refuses a join whose code from `join + from` (past the window path) to
/// its end reads `r12`, where the opening keeps the window, other than the
/// epilogue's `pop r12`, branches back into the opening or the window path,
/// or jumps somewhere it can't tell: such a join could read the window on the
/// path a plugin's join runs, which passes none.
fn reads_no_window_after(ix: &Index<'_>, join: usize, from: usize) -> Found<()> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let func = ix
      .function(join)
      .ok_or_else(|| format!("no function bounds for the join at {join:#x}"))?;
   let start = join + from;
   if func.end <= start {
      return Err(format!("the join at {join:#x} ends inside its opening"));
   }
   let code = ix
      .image
      .read(start, func.end - start)
      .ok_or_else(|| format!("the join at {join:#x} is unreadable past its check"))?;
   let window = |reg: Register| matches!(reg, Register::R12 | Register::R12D | Register::R12W | Register::R12L);
   let mut decoder = Decoder::with_ip(64, code, start as u64, DecoderOptions::NONE);
   while decoder.can_decode() {
      let insn = decoder.decode();
      if insn.is_invalid() {
         return Err(format!("undecodable code at {:#x} in the join", insn.ip()));
      }
      if insn.mnemonic() == Mnemonic::Pop && insn.op0_register() == Register::R12 {
         continue;
      }
      let target = usize::try_from(insn.near_branch_target()).unwrap_or(usize::MAX);
      if insn.is_jcc_short_or_near() || insn.is_jmp_short_or_near() {
         if (join..start).contains(&target) {
            return Err(format!("the join branches back into its opening at {:#x}", insn.ip()));
         }
      } else if matches!(insn.mnemonic(), Mnemonic::Jmp) && !insn.is_call_near_indirect() {
         // An indirect jump inside the function could land anywhere in it;
         // one through a GOT slot is a tail call out of it.
         let tail_call = insn.op0_kind() == OpKind::Memory && insn.is_ip_rel_memory_operand();
         if !tail_call {
            return Err(format!("the join jumps somewhere unknown at {:#x}", insn.ip()));
         }
      }
      let reads = (0..insn.op_count()).any(|at| {
         match insn.op_kind(at) {
            OpKind::Register => window(insn.op_register(at)),
            OpKind::Memory => window(insn.memory_base()) || window(insn.memory_index()),
            _ => false,
         }
      });
      if reads {
         return Err(format!("the join uses the window register at {:#x}, past its check", insn.ip()));
      }
   }
   Ok(())
}

#[cfg(test)]
mod join_call_tests {
   use super::*;

   #[test]
   fn the_opening_reads_and_its_slots_line_up() {
      let opening = opening();
      assert_eq!(opening.len(), 0x71);
      for (rel, from) in [VOICES_REL, STORE_REL, BUSY_REL] {
         assert!(opening[rel..rel + 4].iter().all(Option::is_none));
         assert_eq!(from, rel + 4);
      }
      assert_eq!(opening[BUSY_REL.1 + 2], Some(0x74));
      assert_eq!(opening[BUSY_REL.1 + 3], None);
      assert_eq!(opening[BUSY_REL.1 + 4], Some(0x48));
   }
}
