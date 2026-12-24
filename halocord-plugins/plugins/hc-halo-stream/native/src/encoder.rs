//! The Go Live encoder's own bit rate ceiling.
//!
//! The limits hook ([`crate::locate`]) raises what the send stream may take, but the encoder is
//! configured separately: a function (media+0x469b820 in 2.0.100825) builds one layer `{least,
//! start, most}` (`u64`s in a fresh 32-byte box) with Discord's 9 or 3.5 Mbit/s as the most unless
//! the app set one, and hands `Vec{cap, pointer, length}` of layers to a function it calls through
//! the GOT (media+0x4ff8d59), which sums them into the encoder's rate allocation. Nothing else
//! calls that one. Hooking it raises each layer's most to the cap before Discord's own code runs,
//! on the same thread, in the box the caller just made.
//!
//! Found by the caller's code shape (its `mov edx, 9000000; mov ebx, 3500000`, unique in the
//! library), the box's three stores, the vector handed over and the call, all in order; the GOT
//! slot's target is read from memory and must start with the callee's own prologue, and the slot
//! must have that one user.

use crate::scan::{
   Library,
   Pat,
   function_of,
   i32_at,
   matches,
   may_write_rbx,
   pat,
};

/// `mov edx, 9000000; mov ebx, 3500000`: the caller's two defaults.
pub const DEFAULTS: &str = "ba 40 54 89 00 bb e0 67 35 00";
/// `mov edi, 0x20; mov esi, 8`: the layer's box, 32 bytes.
const BOX: &str = "bf 20 00 00 00 be 08 00 00 00";
/// `test rax, rax; je; mov rbx, rax`: the box kept in rbx.
const BOX_IN_RBX: &str = "48 85 c0 0f 84 .. .. .. .. 48 89 c3";
/// `mov qword [rsp+0x10], 1; mov [rsp+0x18], rbx; mov qword [rsp+0x20], 1`: the vector made as
/// `{cap 1, pointer: the box, length 1}`.
const VEC_INIT: &str = "48 c7 44 24 10 01 00 00 00 48 89 5c 24 18 48 c7 44 24 20 01 00 00 00";
/// `mov [rbx], r13; mov [rbx+8], rcx; mov [rbx+0x10], rbp`: least, start, most into the box.
const STORES: &str = "4c 89 2b 48 89 4b 08 48 89 6b 10";
/// The vector `{cap, pointer, length}` moved from rsp+0x10 to rsp+0x60.
const MOVE: &str = "48 8b 4c 24 20 48 89 4c 24 70 48 8b 4c 24 10 48 89 4c 24 60 48 8b 4c 24 18 48 89 4c 24 68";
/// `lea rdi, [rsp+0x10]; lea rdx, [rsp+0x60]; mov ecx, 1; mov rsi, r12; call [rip+disp32]`.
const CALL: &str = "48 8d 7c 24 10 48 8d 54 24 60 b9 01 00 00 00 4c 89 e6 ff 15 .. .. .. ..";
/// The callee's prologue: pushes, its frame, and its five arguments kept (r8d, rsi, rdi, rdx,
/// rcx).
pub const CALLEE: &str = "55 41 57 41 56 41 55 41 54 53 48 83 ec 28 44 89 c5 48 89 74 24 10 48 89 fb 48 89 54 24 18 48 89 4c 24 20";

/// Where the layers are: the vector the callee gets in rdx holds the pointer at +8 and the length
/// at +0x10; each layer is 32 bytes with the most at +0x10 (least +0, start +8).
pub const VEC_POINTER: usize = 8;
pub const VEC_LENGTH: usize = 0x10;
pub const LAYER_SIZE: usize = 0x20;
pub const LAYER_LEAST: usize = 0;
pub const LAYER_START: usize = 8;
pub const LAYER_MOST: usize = 0x10;
/// The most layers a vector may hold for the hook to touch it.
pub const MOST_LAYERS: u64 = 8;

/// How far after the defaults the rest must lie.
const WINDOW: usize = 0x300;

fn first(window: &[u8], shape: &[Pat]) -> Option<usize> {
   (0..window.len()).find(|&at| matches(&window[at..], shape))
}

/// In the caller's code from its defaults on: the call's offset in `window` and its GOT
/// displacement, when every landmark is there in order.
///
/// # Errors
///
/// Names the first landmark missing or out of order.
pub fn find_call(window: &[u8]) -> Result<(usize, i32), &'static str> {
   if !matches(window, &pat(DEFAULTS)) {
      return Err("the caller's defaults are not where expected");
   }
   let boxed = first(window, &pat(BOX)).ok_or("the layer's 32-byte box is missing")?;
   let kept = first(window, &pat(BOX_IN_RBX)).ok_or("the box isn't kept in rbx")?;
   let stores = first(window, &pat(STORES)).ok_or("the layer's three stores are missing")?;
   let made = first(window, &pat(VEC_INIT)).ok_or("the layers' vector isn't made as expected")?;
   let moved = first(window, &pat(MOVE)).ok_or("the layers' vector is not handed over as expected")?;
   let call = first(window, &pat(CALL)).ok_or("the call to the layers' function is missing")?;
   if !(boxed < kept && kept < stores && stores < made && made < moved && moved < call) {
      return Err("the caller's landmarks are out of order");
   }
   // The box must still be in rbx where the vector takes it.
   let held = window.get(kept + pat(BOX_IN_RBX).len()..made).ok_or("short code")?;
   if may_write_rbx(held) {
      return Err("rbx may change between the box and the vector");
   }
   let disp = i32_at(window, call + 20).ok_or("short code")?;
   Ok((call + 18, disp))
}

/// What the file says about the hook: the call site's address and its GOT slot's (both relative
/// to the library's load address).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
   pub call: u64,
   pub slot: u64,
}

/// Finds the call and its slot in the library file.
///
/// # Errors
///
/// When the defaults aren't there exactly once, a landmark is missing, or the slot has another
/// user.
pub fn find_in_file(library: &Library) -> Result<Layers, String> {
   let hits = library.find(&pat(DEFAULTS))?;
   let [hit] = hits.as_slice() else {
      return Err(format!("the encoder setup's defaults were found {} times (one wanted)", hits.len()));
   };
   let window = library.read(*hit, WINDOW)?;
   let (call_at, disp) = find_call(&window)?;
   let call = library.addr_of(hit + call_at as u64).ok_or("the call is outside the code")?;
   let defaults = library.addr_of(*hit).ok_or("the defaults are outside the code")?;
   let starts = library.function_starts()?;
   if function_of(&starts, defaults).is_none() || function_of(&starts, defaults) != function_of(&starts, call) {
      return Err("the defaults and the call are not in one function".to_owned());
   }
   let slot = (call + 6).checked_add_signed(i64::from(disp)).ok_or("bad displacement")?;
   let users = library.references_to(slot)?;
   if users != [call] {
      return Err(format!("the layers' GOT slot has {} users (one wanted)", users.len()));
   }
   Ok(Layers { call, slot })
}

/// Whether the code at the slot's target is the layers' function, from the library file.
///
/// # Errors
///
/// When the target is outside the file or its prologue differs.
pub fn check_callee(library: &Library, target: u64) -> Result<(), String> {
   if library.function_starts()?.binary_search(&target).is_err() {
      return Err("the layers' GOT slot doesn't point at a function's start".to_owned());
   }
   let offset = library.offset_of(target).ok_or("the layers' function is outside the library")?;
   let shape = pat(CALLEE);
   let code = library.read(offset, shape.len())?;
   if matches(&code, &shape) { Ok(()) } else { Err("the layers' function doesn't start as expected".to_owned()) }
}

/// The most to write for a layer `{least, start, most}`, or None to leave it: only a layer that
/// reads as one (least at most start at most most) and that Discord gives more than its lower
/// default is raised, never lowered, and only while a cap is set.
#[must_use]
pub fn raised_layer(least: u64, start: u64, most: u64, cap: u64, sd_default: u64) -> Option<u64> {
   if least > start || start > most {
      return None;
   }
   crate::cap::raised(most, cap, sd_default)
}

#[cfg(test)]
mod tests {
   use super::*;

   /// The caller's landmarks in order, as made-up code around them. No bytes are copied from
   /// Phoenix beyond the landmarks; `tests/locate_real.rs` checks the installed library.
   fn caller() -> Vec<u8> {
      let mut code = Vec::new();
      let mut put = |shape: &str| code.extend(pat(shape).into_iter().map(|byte| byte.unwrap_or(0x11)));
      put(DEFAULTS);
      put("90 90 90");
      put(BOX);
      put("ff 15 00 00 00 00");
      put(BOX_IN_RBX);
      put("90 90");
      put(STORES);
      put("90");
      put(VEC_INIT);
      put(MOVE);
      put("90 90");
      put(CALL);
      code.resize(WINDOW, 0xcc);
      code
   }

   #[test]
   fn the_call_is_found() {
      let code = caller();
      let (call, disp) = find_call(&code).expect("found");
      assert_eq!(&code[call..call + 2], &[0xff, 0x15]);
      assert_eq!(disp, 0x1111_1111);
   }

   #[test]
   fn a_changed_caller_is_refused() {
      let code = caller();
      for (what, shape) in [("box", BOX), ("box in rbx", BOX_IN_RBX), ("stores", STORES), ("vector", VEC_INIT), ("move", MOVE)] {
         let at = (0..code.len()).find(|&at| matches(&code[at..], &pat(shape))).unwrap();
         let mut changed = code.clone();
         changed[at] ^= 0xff;
         assert!(find_call(&changed).is_err(), "{what}");
      }
      assert!(find_call(&code[1..]).is_err(), "not at the defaults");
      // rbx overwritten between keeping the box and making the vector.
      let at = (0..code.len()).find(|&at| matches(&code[at..], &pat(STORES))).unwrap();
      let mut changed = code.clone();
      changed[at - 2..at].copy_from_slice(&[0x5b, 0x90]);
      assert!(find_call(&changed).is_err(), "pop rbx");
   }

   #[test]
   fn only_real_layers_over_the_lower_default_are_raised() {
      let sd = 3_500_000;
      assert_eq!(raised_layer(500_000, 600_000, 9_000_000, 50_000_000, sd), Some(50_000_000));
      assert_eq!(raised_layer(150_000, 2_500_000, 2_500_000, 50_000_000, sd), None, "camera-sized layer");
      assert_eq!(raised_layer(500_000, 600_000, 9_000_000, 0, sd), None, "no cap");
      assert_eq!(raised_layer(9_000_000, 600_000, 9_000_000, 50_000_000, sd), None, "not a layer");
      assert_eq!(raised_layer(500_000, 600_000, 60_000_000, 50_000_000, sd), None, "never lowered");
   }
}
