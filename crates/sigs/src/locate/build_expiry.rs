//! The build-expiry killswitch: `types-foundation`'s `build_expiry` state,
//! the one answer every consumer of the build stamp reads.
//!
//! From the connection that drops the socket once the stamp is 14 days old
//! to the "This build expires in 7 days" nag and the "Build expired"
//! screen.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Op,
      Step,
      Value,
      flow::{
         self,
         Val,
      },
   },
   locate::x86_frame,
};

/// 14 days in milliseconds, added to the build stamp for the expiry instant.
const EXPIRY: u64 = 14 * 86_400_000;
/// 7 days in milliseconds, when the nag starts.
const NAG: u64 = 7 * 86_400_000;
/// The release channel the function dispatches on first, `+0x11` or `+0x12`
/// on the newer struct.
const CHANNEL: [isize; 2] = [0x11, 0x12];
/// How far into the function the channel compare sits: x86 tests alpha (3)
/// or ranges over the channels, arm64 walks 1, 2 and 3.
const OPENING: usize = 8;

/// `build_expiry`'s state function and its own "not expiring" tail.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct BuildExpiry {
   /// Where the runtime writes the tail: the function's entry, or the branch
   /// in a straight-line head that zeroes the tag and skips the tail.
   pub state: usize,
   /// Where the tail storing the "not expiring" tag and returning starts. It
   /// reads nothing relative to where it runs, so its bytes work at `state`.
   pub tail:  usize,
   pub len:   usize,
}

/// Finds [`BuildExpiry`] among what the functions panicking in
/// `build_expiry.rs` call, two calls deep.
///
/// The state function opens on a compare of the release channel, holds the
/// 14- and 7-day constants, and ends one arm storing the zero tag through the
/// return slot (or zeroing the return register) and returning: that arm is
/// the tail the rewrite copies to its entry, read from the shipped code rather
/// than assumed. Windows 0.1.0.2383 zeroes the tag on entry and branches past
/// the tail, so there the tail goes over that branch.
pub fn state(ix: &Index<'_>) -> Found<BuildExpiry> {
   let found = candidates(ix)
      .iter()
      .filter(|func| opens(&func.head(OPENING)))
      .filter_map(|func| expiry(ix, func))
      .collect::<Vec<_>>();
   crate::one("build expiry state", &found)
}

/// The state's twin that answers through the return slot, beside the one
/// [`state`] finds (Linux x86-64 2.0.100825 and 2.0.101321).
///
/// Those builds read the twin for the "This build expires in N days" nag and
/// "Build expired". [`state`] passes it over: its zero tag is stored where two
/// paths meet, so no straight path proves the zero.
///
/// The twin opens like the state and holds the same two constants. Its entry
/// zeroes a register, a head of compares branches to a store of that
/// register through the slot, and nothing but moving the slot into the
/// return register follows before the return. The tail is written over that
/// branch, so the entry falls through to it with the register still zero.
///
/// Windows x86-64 2.0.100825 keeps a twin that answers in registers
/// instead: a head of compares branches past `xor eax, eax`, a move into
/// `rdx` and `ret`, and that tail goes over the entry ([`register_tail`]).
/// Unpatched, it still shows "This build expires in N days".
///
/// `Ok(None)` when no candidate has such a tail: other builds keep only the
/// state.
pub fn twin(ix: &Index<'_>) -> Found<Option<BuildExpiry>> {
   let slot = ix.isa.slot().ok_or_else(|| "no return slot on this ISA".to_owned())?;
   let found = candidates(ix)
      .iter()
      .filter(|func| opens(&func.head(OPENING)))
      .filter(|func| expiry(ix, func).is_none())
      .filter_map(|func| {
         let steps = func.steps();
         (holds(&steps, EXPIRY) && holds(&steps, NAG)).then_some(())?;
         branch_tail(&steps, slot).or_else(|| register_tail(&steps)).map(|(site, tail, len)| {
            BuildExpiry {
               state: site,
               tail,
               len,
            }
         })
      })
      .collect::<Vec<_>>();
   match found[..] {
      [] => Ok(None),
      [only] => Ok(Some(only)),
      _ => Err(format!("build expiry twin matched {} times", found.len())),
   }
}

/// The twin's tail: the entry zeroes `reg`, then only compares up to a
/// conditional branch whose target stores `reg` (4 bytes) through `slot` and
/// returns the slot. Returns the branch's address, the store's and the
/// tail's length.
fn branch_tail(steps: &[Step], slot: u8) -> Option<(usize, usize, usize)> {
   let Op::Imm { reg, value: 0 } = steps.first()?.op else {
      return None;
   };
   let branch = steps.iter().take(OPENING).position(|step| matches!(step.op, Op::Branch(_)))?;
   let Op::Branch(target) = steps[branch].op else {
      return None;
   };
   // Between the zeroing and the branch, nothing writes a register: only
   // compares of fields or registers, which set flags.
   let head_clean = steps[1..branch].iter().all(|step| {
      matches!(step.op, Op::CmpMem { .. } | Op::Cmp { .. } | Op::TestMem { .. })
         && step.writes == 0
   });
   if !head_clean {
      return None;
   }
   let at = steps.iter().position(|step| step.at == target)?;
   let stores_zero = matches!(
      steps[at].op,
      Op::Store { value: Value::Reg(stored), base, offset: 0, size: 4 }
         if stored == reg && base == slot
   );
   if !stores_zero {
      return None;
   }
   let after = steps.get(at + 1..)?;
   let ret = after.iter().position(|step| step.op == Op::Ret)?;
   let moves_slot = after[..ret]
      .iter()
      .all(|step| matches!(step.op, Op::Move { dst: 0, src } if src == slot));
   if ret > 1 || !moves_slot {
      return None;
   }
   let end = after[ret].at + usize::from(after[ret].len);
   let (site, len) = (steps[branch].at, end - steps[at].at);
   // The tail covers the branch and what follows it: no direct jump may land
   // inside what it overwrites.
   let lands_inside = steps.iter().any(|step| {
      matches!(step.op, Op::Branch(to) | Op::Jump(to) if to > site && to < site + len)
   });
   if lands_inside {
      return None;
   }
   Some((site, steps[at].at, len))
}

/// The in-register twin's tail: only flag-setting compares up to a
/// conditional branch, then, falling through, zeroing the return register,
/// at most one move into another register and the return. Returns the
/// entry, the zeroing's address and the tail's length.
///
/// The tail goes over the entry, not the branch: later paths of 2.0.100825
/// jump back into the tail itself (`je` to the zeroing, `jne` to the move),
/// so the tail stays where it is and the head of compares it replaces is
/// never a jump target.
fn register_tail(steps: &[Step]) -> Option<(usize, usize, usize)> {
   let branch = steps.iter().take(OPENING).position(|step| matches!(step.op, Op::Branch(_)))?;
   let head_clean = branch > 0
      && steps[..branch].iter().all(|step| {
         matches!(step.op, Op::CmpMem { .. } | Op::Cmp { .. } | Op::TestMem { .. })
            && step.writes == 0
      });
   if !head_clean {
      return None;
   }
   let after = steps.get(branch + 1..)?;
   if after.first()?.op != (Op::Imm { reg: 0, value: 0 }) {
      return None;
   }
   let ret = after.iter().position(|step| step.op == Op::Ret)?;
   let moves = after[1..ret]
      .iter()
      .all(|step| matches!(step.op, Op::Move { dst, .. } if dst != 0));
   if ret > 2 || !moves {
      return None;
   }
   // Straight-line: each step starts where the one before it ends.
   let contiguous = after[..=ret]
      .windows(2)
      .all(|pair| pair[0].at + usize::from(pair[0].len) == pair[1].at);
   if !contiguous {
      return None;
   }
   let start = after[0].at;
   let end = after[ret].at + usize::from(after[ret].len);
   let (site, len) = (steps[0].at, end - start);
   // The copy may not reach the tail it copies, and no direct jump may land
   // inside what it overwrites.
   if site + len > start {
      return None;
   }
   let lands_inside = steps.iter().any(|step| {
      matches!(step.op, Op::Branch(to) | Op::Jump(to) if to > site && to < site + len)
   });
   if lands_inside {
      return None;
   }
   Some((site, start, len))
}

/// What the functions panicking in `build_expiry.rs` call, two calls deep,
/// and what the callers of the ones holding both constants call beside them.
fn candidates<'a>(ix: &'a Index<'_>) -> Vec<Func<'a>> {
   let callees = |func: &Func<'_>| {
      func
         .calls()
         .into_iter()
         .filter_map(|callee| ix.function(callee).filter(|func| func.start == callee))
         .collect::<Vec<_>>()
   };
   let mut near = ix
      .source("build_expiry.rs")
      .iter()
      .flat_map(callees)
      .collect::<Vec<_>>();
   near.extend(near.iter().flat_map(callees).collect::<Vec<_>>());
   // 101056 calls the state only beside its in-register twin, from functions
   // that no longer panic in `build_expiry.rs`.
   let beside = near
      .iter()
      .filter(|func| holds(&func.steps(), EXPIRY) && holds(&func.steps(), NAG))
      .flat_map(|func| func.callers().iter().flat_map(callees).collect::<Vec<_>>())
      .collect::<Vec<_>>();
   near.extend(beside);
   near.sort_unstable_by_key(|func| func.start);
   near.dedup_by_key(|func| func.start);
   near
}

/// A one-byte load of the channel, then a compare on it, or a compare of
/// the channel in place.
fn opens(head: &[Step]) -> bool {
   if head.iter().any(
      |step| matches!(step.op, Op::CmpMem { offset, size: 1, .. } if CHANNEL.contains(&offset)),
   ) {
      return true;
   }
   let Some(load) = head.iter().position(|step| {
      matches!(step.op, Op::Load { offset, size: 1, .. } if CHANNEL.contains(&offset))
   }) else {
      return false;
   };
   head[load..]
      .iter()
      .any(|step| matches!(step.op, Op::Cmp { .. }))
}

/// Whether `steps` hold `want`. x86 adds the 14 days to a register and
/// compares with the 7; arm64 builds both with `mov` and `movk`.
fn holds(steps: &[Step], want: u64) -> bool {
   steps.iter().any(|step| {
      match step.op {
         Op::Imm { value, .. } | Op::Cmp { value, .. } => value == want,
         Op::Offset { offset, .. } => u64::try_from(offset).is_ok_and(|offset| offset == want),
         _ => false,
      }
   })
}

fn expiry(ix: &Index<'_>, func: &Func<'_>) -> Option<BuildExpiry> {
   let steps = func.steps();
   if !holds(&steps, EXPIRY) || !holds(&steps, NAG) {
      return None;
   }
   let slot = ix.isa.slot()?;
   let mut tails = Vec::new();
   flow::walk(ix.isa, &steps, |at, step, regs| {
      let zero = match step.op {
         Op::Store {
            value,
            base,
            offset: 0,
            size: 4,
         } if base == slot => {
            match value {
               Value::Imm(value) => value == 0,
               Value::Reg(reg) => {
                  ix.isa.zero() == Some(reg) || regs[usize::from(reg)] == Val::Imm(0)
               },
            }
         },
         _ => false,
      };
      if zero {
         tails.push(at);
      }
   });
   let zero = ix.isa.zero();
   // Linux x86-64 0.1.0.2334 returns the state in registers: zeroing the
   // return register and returning is the tail. macOS x86-64 keeps frame
   // pointers, so its tail pops rbp and goes after the entry's frame setup.
   let frame = match ix.isa {
      Isa::X86_64 { .. } => x86_frame(ix, &steps),
      _ => 0,
   };
   let in_register = || {
      if frame > 0 {
         let site = steps[frame - 1].at + usize::from(steps[frame - 1].len);
         return steps.windows(3).find_map(|three| {
            (three[0].op == (Op::Imm { reg: 0, value: 0 })
               && ix.image.read(three[1].at, 1) == Some(&[0x5D][..])
               && three[2].op == Op::Ret)
               .then(|| {
                  let len = three.iter().map(|step| usize::from(step.len)).sum();
                  (Some(site), three[0].at, len)
               })
         });
      }
      steps.windows(2).find_map(|pair| {
         matches!((pair[0].op, pair[1].op), (Op::Imm { reg: 0, value: 0 }, Op::Ret))
            .then(|| (None, pair[0].at, usize::from(pair[0].len) + usize::from(pair[1].len)))
      })
   };
   let found = tails.into_iter().find_map(|at| tail(&steps, at, slot, zero)).or_else(in_register);
   found.map(|(site, tail, len)| {
      BuildExpiry {
         state: site.unwrap_or(func.start),
         tail,
         len,
      }
   })
}

/// The tail around the zero store at `steps[at]`: the zeroing of its register
/// right before it unless it stores the zero register, then nothing but
/// moving the slot into the return register until the return. With a branch
/// right before it and no other control flow ahead of that, the entry falls
/// through to it with the register zeroed, so the tail is written over the
/// branch, the site returned first.
fn tail(
   steps: &[Step],
   at: usize,
   slot: u8,
   zero: Option<u8>,
) -> Option<(Option<usize>, usize, usize)> {
   let straight = |head: &[Step]| {
      !head
         .iter()
         .any(|step| matches!(step.op, Op::Branch(_) | Op::Jump(_) | Op::Call(_) | Op::Ret))
   };
   let (site, start) = match (at.checked_sub(1).map(|before| steps[before].op), steps[at].op) {
      (_, Op::Store { value: Value::Imm(0), .. }) => (None, at),
      (_, Op::Store { value: Value::Reg(stored), .. }) if zero == Some(stored) => (None, at),
      (Some(Op::Imm { reg, value: 0 }), Op::Store { value: Value::Reg(stored), .. })
         if reg == stored =>
      {
         (None, at - 1)
      },
      // `expiry` only passes stores of a register holding zero.
      (Some(Op::Branch(_)), Op::Store { .. }) if straight(&steps[..at - 1]) => {
         (Some(steps[at - 1].at), at)
      },
      _ => return None,
   };
   let after = steps.get(at + 1..)?;
   let ret = after.iter().position(|step| step.op == Op::Ret)?;
   let moves_slot = after[..ret]
      .iter()
      .all(|step| matches!(step.op, Op::Move { dst: 0, src } if src == slot));
   if ret > 1 || !moves_slot {
      return None;
   }
   let end = after[ret].at + usize::from(after[ret].len);
   Some((site, steps[start].at, end - steps[start].at))
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::index::Native;

   const fn at(at: usize, len: u8, op: Op, writes: u32) -> Step {
      Step { at, len, op, writeback: None, writes, native: Native::X86(iced_x86::Mnemonic::Nop) }
   }

   /// The in-register twin of 2.0.100825, with the later paths that jump back
   /// into its zeroing (`je`) and its move (`jne`).
   fn twin(late: usize) -> Vec<Step> {
      vec![
         at(0x570, 4, Op::CmpMem { base: 1, offset: 0x11, size: 1, value: 0 }, 0),
         at(0x574, 2, Op::Branch(0x57c), 0),
         at(0x576, 2, Op::Imm { reg: 0, value: 0 }, 1),
         at(0x578, 3, Op::Move { dst: 2, src: 8 }, 1 << 2),
         at(0x57b, 1, Op::Ret, 0),
         at(0x59f, 2, Op::Branch(0x576), 0),
         at(0x5a9, 2, Op::Branch(late), 0),
      ]
   }

   #[test]
   fn tail_goes_over_the_entry() {
      assert_eq!(register_tail(&twin(0x578)), Some((0x570, 0x576, 6)));
   }

   #[test]
   fn no_tail_when_a_jump_lands_in_the_entry() {
      assert_eq!(register_tail(&twin(0x572)), None);
   }
}
