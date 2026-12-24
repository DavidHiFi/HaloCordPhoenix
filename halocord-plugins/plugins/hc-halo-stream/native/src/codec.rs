//! Which codec Go Live sends: follow the codec Discord's server picked for everyone watching.
//!
//! Discord's voice server tells each connection one video codec that every member can decode
//! (op 4, and op 14 when someone joins or leaves); the official clients encode exactly that one,
//! and a viewer's client drops video in any other payload type. Phoenix's media engine also keeps
//! its own pick from what it knows of each viewer's codecs (media+0x4657fb0 in 2.0.100825 stores
//! it at state+0x5a90 and sets state+0x5a86 while the stream has viewers). Its send codec plan
//! (media+0x467aaa0) tries that own pick first while the flag is set and the server's codec only
//! after it; with the flag clear it tries the server's first. A viewer whose client can't play
//! AV1 gets the server's switch to H.265 (op 14), yet the plan keeps the engine's own pick, AV1,
//! and the viewer sees "failed to start stream".
//!
//! The hook runs the plan with the flag clear and puts it back after, so the plan takes the
//! server's codec when there is one (and the engine's own pick when there isn't). The plan runs
//! on the media control thread after every codec, offer or viewer change, so it follows each
//! op 14 both ways. The flag is only read by the plan; it is written only outside it.
//!
//! Found by the plan's prologue and its first field reads (unique in the library), the flag's
//! two tests inside the same function (the only two in the library), on the checked build only.

use crate::scan::{
   Library,
   function_of,
   pat,
};

/// The plan's start: six pushes, `sub rsp, 0x188`, `cmp qword [rdi+0x4a40], -1` (no codecs
/// negotiated yet), `je`, `mov rbx, rdi`, `mov [rsp+0x180], rsi`, `movzx ebp, byte [rdi+0x5a90]`
/// (the engine's own pick).
pub const PROLOGUE: &str = "55 41 57 41 56 41 55 41 54 53 48 81 ec 88 01 00 00 48 83 bf 40 4a 00 00 ff \
                            0f 84 .. .. .. .. 48 89 fb 48 89 b4 24 80 01 00 00 0f b6 af 90 5a 00 00";
/// `cmp byte [rbx+0x5a86], 0`: the plan's test of the flag.
pub const FLAG_TEST: &str = "80 bb 86 5a 00 00 00";
/// The flag's offset in the connection state (the plan's first argument).
pub const FLAG: usize = 0x5a86;

/// The plan's address relative to the library's load address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
   pub function: u64,
}

/// Checks a found prologue and the flag tests: the prologue starts a function, and the library's
/// flag tests are exactly two, both inside that function.
///
/// # Errors
///
/// Names what is missing or out of place.
pub fn check(starts: &[u64], prologue: &[u64], tests: &[u64]) -> Result<Plan, String> {
   let [function] = prologue else {
      return Err(format!("the send codec plan's start was found {} times (one wanted)", prologue.len()));
   };
   if starts.binary_search(function).is_err() {
      return Err("the send codec plan's start is not a function's start".to_owned());
   }
   if tests.len() != 2 {
      return Err(format!("the viewers' codec flag is tested {} times (two wanted)", tests.len()));
   }
   if tests.iter().any(|test| function_of(starts, *test) != Some(*function)) {
      return Err("a test of the viewers' codec flag is outside the send codec plan".to_owned());
   }
   Ok(Plan { function: *function })
}

/// Finds the plan in the library file.
///
/// # Errors
///
/// When a landmark is missing, repeated or out of place.
pub fn find_in_file(library: &Library) -> Result<Plan, String> {
   let to_addr = |offsets: Vec<u64>| -> Result<Vec<u64>, String> {
      offsets.into_iter().map(|offset| library.addr_of(offset).ok_or_else(|| "outside the code".to_owned())).collect()
   };
   let prologue = to_addr(library.find(&pat(PROLOGUE))?)?;
   let tests = to_addr(library.find(&pat(FLAG_TEST))?)?;
   check(&library.function_starts()?, &prologue, &tests)
}

/// What the detour does with the flag it finds: `Some(0)` to clear it for the plan, or None to
/// leave it. Only a set flag is cleared, and only while following the server.
#[must_use]
pub fn cleared(flag: u8, follow: bool) -> Option<u8> {
   (follow && flag != 0).then_some(0)
}

/// The shape as bytes, for tests that build made-up code around it.
#[cfg(test)]
fn bytes(shape: &[crate::scan::Pat]) -> Vec<u8> {
   shape.iter().map(|byte| byte.unwrap_or(0x11)).collect()
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::scan::find;

   #[test]
   fn the_shapes_are_well_formed() {
      let prologue = pat(PROLOGUE);
      assert_eq!(prologue.len(), 49);
      assert_eq!(&bytes(&prologue)[..2], &[0x55, 0x41]);
      // The flag test names the flag's offset.
      let test = bytes(&pat(FLAG_TEST));
      assert_eq!(usize::from(u16::from_le_bytes([test[2], test[3]])), FLAG);
   }

   #[test]
   fn the_plan_is_found_in_made_up_code() {
      let mut code = vec![0xcc_u8; 0x40];
      code.extend(bytes(&pat(PROLOGUE)));
      code.extend([0x90; 0x20]);
      code.extend(bytes(&pat(FLAG_TEST)));
      code.extend([0x90; 0x10]);
      code.extend(bytes(&pat(FLAG_TEST)));
      code.extend([0xc3; 0x10]);
      let starts = [0x0, 0x40, code.len() as u64];
      let prologue: Vec<u64> = find(&code, &pat(PROLOGUE)).into_iter().map(|at| at as u64).collect();
      let tests: Vec<u64> = find(&code, &pat(FLAG_TEST)).into_iter().map(|at| at as u64).collect();
      assert_eq!(check(&starts, &prologue, &tests), Ok(Plan { function: 0x40 }));
   }

   #[test]
   fn a_changed_library_is_refused() {
      let starts = [0x0, 0x40, 0x200, 0x400];
      assert!(check(&starts, &[], &[0x60, 0x80]).is_err(), "no plan");
      assert!(check(&starts, &[0x40, 0x200], &[0x60, 0x80]).is_err(), "two plans");
      assert!(check(&starts, &[0x41], &[0x60, 0x80]).is_err(), "not a function's start");
      assert!(check(&starts, &[0x40], &[0x60]).is_err(), "one test");
      assert!(check(&starts, &[0x40], &[0x60, 0x80, 0x90]).is_err(), "three tests");
      assert!(check(&starts, &[0x40], &[0x60, 0x210]).is_err(), "a test in another function");
      assert_eq!(check(&starts, &[0x40], &[0x60, 0x1ff]), Ok(Plan { function: 0x40 }));
   }

   #[test]
   fn only_a_set_flag_is_cleared_and_only_while_following() {
      assert_eq!(cleared(1, true), Some(0));
      assert_eq!(cleared(0, true), None);
      assert_eq!(cleared(1, false), None);
      assert_eq!(cleared(0, false), None);
   }
}
