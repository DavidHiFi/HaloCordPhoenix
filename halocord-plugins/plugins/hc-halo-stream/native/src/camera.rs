//! The camera check: a read-only look at where the camera's 720p30 comes from.
//!
//! The media engine respecs the camera's encoder layer for a pixel budget in one function
//! (media+0x4505920 in 2.0.100825, "camera layer respecced for the pixel budget"). On the camera
//! send stream's state (its first argument) it runs only when `+0x2c70` is 2, and then:
//!
//! - the capture's size is `+0x37ec`/`+0x37f0` when the byte at `+0x37e8` is set, otherwise
//!   `+0x3a8c`/`+0x3a90`; when `+0x3a88` is 2 there is none and it returns at once;
//! - the budget is `+0x3e58 × +0x3e5c`, or the pixel count at `+0x37bc` when that is less (or the
//!   first is 0), but only when the limit at `+0x37b8` is set, `+0x37bc` is above 0 and the byte at
//!   `+0x41a0` is clear; it is the capture's own size when `+0x41a0` is set or `+0x41af` is 0;
//! - the frame rate is `+0x3e60`, at most `+0x37c0` while the limit is set;
//! - an unchanged budget (`+0x30` is 1 and `+0x38` holds it) leaves the layer as it is; a new one
//!   is stored there.
//!
//! The limit at `+0x37b8` is set from the engine's video send commands (media+0x4506c14 copies 20
//! bytes from the command into `+0x37bc..+0x37d0`). Which of these holds 1280 x 720 at 30 fps is
//! what the check shows: [`Snapshot`] keeps them, read before and after Discord's own function,
//! and never writes anything. Each field is read only under the test the function itself makes
//! before it reads it (an `Option`'s payload only when it is set), so nothing unset is read.
//!
//! The function is found in the media library's file by its start (the `+0x2c70` test and the
//! frame that follows) and the budget's reads, and only on a build checked by hand.

use crate::scan::{
   self,
   Library,
};

/// The function's start: `cmp dword [rdi + 0x2c70], 2; jne ...; push rbp; push r15; push r14;
/// push r13; push r12; push rbx; sub rsp, 0x138; mov rbx, rdi`.
pub const START: &str = "83 bf 70 2c 00 00 02 0f 85 .. .. .. .. 55 41 57 41 56 41 55 41 54 53 48 81 ec 38 01 00 00 48 89 fb";
/// The budget's reads: `mov ecx, [rbx + 0x3e58]; mov r13d, [rbx + 0x3e5c]; imul r13, rcx;
/// movzx r12d, byte [rbx + 0x37b8]`.
pub const BUDGET: &str = "8b 8b 58 3e 00 00 44 8b ab 5c 3e 00 00 4c 0f af e9 44 0f b6 a3 b8 37 00 00";
/// The pixel count's read: `mov ecx, [rbx + 0x37bc]`.
pub const COUNT: &str = "8b 8b bc 37 00 00";
/// Where the budget's reads must start, from the function's start.
pub const BUDGET_AT: usize = 0x76;
/// The most bytes the function may have (2.0.100825's is 0x5b0).
const MOST_SIZE: u64 = 0x800;

/// The fields of the camera send state the check reads, as offsets.
pub mod field {
   pub const KIND: usize = 0x2c70;
   /// The stored budget: a `u64` tag (1 when one is stored), then the budget.
   pub const SPEC_SET: usize = 0x30;
   pub const SPEC_BUDGET: usize = 0x38;
   /// The limit from the video send commands: a tag byte, then its payload (`+0x37bc..+0x37d0`).
   pub const LIMIT_SET: usize = 0x37b8;
   pub const LIMIT_PIXELS: usize = 0x37bc;
   pub const LIMIT_FPS: usize = 0x37c0;
   pub const LIMIT_REST: usize = 0x37c4;
   /// A word the function tests, and the one after it it reads only when that is set.
   pub const PACE_SET: usize = 0x37d0;
   pub const PACE: usize = 0x37d4;
   pub const CAPTURE_A_SET: usize = 0x37e8;
   pub const CAPTURE_A: usize = 0x37ec;
   pub const CAPTURE_B_KIND: usize = 0x3a88;
   pub const CAPTURE_B: usize = 0x3a8c;
   pub const MAX: usize = 0x3e58;
   pub const WHOLE_CAPTURE: usize = 0x41a0;
   pub const BUDGET_ON: usize = 0x41af;
}

/// Where the function is, relative to the media library's load address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Respec {
   pub function: u64,
}

/// Finds the respec function in the media library's file.
///
/// # Errors
///
/// When a landmark is missing, found more than once, or not where it should be.
pub fn find_in_file(library: &Library) -> Result<Respec, String> {
   let start = scan::pat(START);
   let hits = library.find(&start)?;
   let [hit] = hits.as_slice() else {
      return Err(format!("the camera respec's start was found {} times, not once", hits.len()));
   };
   let function = library.addr_of(*hit).ok_or("the start is outside the file's segments")?;
   let starts = library.function_starts()?;
   if !starts.contains(&function) {
      return Err("the camera respec's start doesn't begin a function".to_owned());
   }
   let end = starts.iter().copied().find(|at| *at > function).ok_or("the function has no end")?;
   let size = end - function;
   if size > MOST_SIZE {
      return Err(format!("the camera respec is {size} bytes, more than expected"));
   }
   let code = library.read(*hit, usize::try_from(size).map_err(|_| "size out of range")?)?;
   check_code(&code)?;
   Ok(Respec { function })
}

/// Checks the function's own code: its start, the budget's reads where they belong, and one read
/// of the pixel count.
///
/// # Errors
///
/// When any of that does not hold.
pub fn check_code(code: &[u8]) -> Result<(), String> {
   if !scan::matches(code, &scan::pat(START)) {
      return Err("the camera respec doesn't start as expected".to_owned());
   }
   if !code.get(BUDGET_AT..).is_some_and(|rest| scan::matches(rest, &scan::pat(BUDGET))) {
      return Err("the camera respec doesn't read its budget where expected".to_owned());
   }
   if scan::find(code, &scan::pat(COUNT)).len() != 1 {
      return Err("the camera respec doesn't read the pixel count once".to_owned());
   }
   Ok(())
}

/// The limit from the video send commands, when it is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
   pub pixels: i32,
   pub fps:    u32,
   /// `+0x37c4..+0x37d0`.
   pub rest:   [u32; 3],
}

/// What the check saw on one call: the fields the budget comes from, and the budget Discord's
/// function stored. With no capture the function returns before any budget, and only that is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
   pub capture:       Option<[u32; 2]>,
   /// `+0x3e58..+0x3e70`: width, height, frame rate and three more.
   pub max:           [u32; 6],
   pub limit:         Option<Limit>,
   pub pace:          Option<u32>,
   pub whole_capture: u8,
   pub budget_on:     u8,
   /// The budget stored after Discord's function, when one is.
   pub stored:        Option<u64>,
}

impl Snapshot {
   /// The budget as the function computes it from these fields (pixels a frame); None when it
   /// returns before computing one (no capture).
   #[must_use]
   pub fn budget(&self) -> Option<u64> {
      let [w, h] = self.capture?;
      let capture = u64::from(w) * u64::from(h);
      let max = u64::from(self.max[0]) * u64::from(self.max[1]);
      let count = self.limit.filter(|limit| self.whole_capture & 1 == 0 && limit.pixels > 0).map(|limit| limit.pixels.unsigned_abs());
      let mut budget = match (max, count) {
         (0, Some(count)) => u64::from(count),
         (0, None) => 0,
         (max, Some(count)) => max.min(u64::from(count)),
         (max, None) => max,
      };
      if self.whole_capture & 1 != 0 || self.budget_on == 0 {
         budget = capture;
      }
      Some(budget)
   }

   /// The check's log line: numbers only.
   #[must_use]
   pub fn json(&self) -> String {
      let Some([w, h]) = self.capture else {
         return "{\"capture\":null,\"budget\":null}".to_owned();
      };
      let limit = self.limit.map_or_else(
         || "null".to_owned(),
         |limit| format!("{{\"pixels\":{},\"fps\":{},\"rest\":{:?}}}", limit.pixels, limit.fps, limit.rest),
      );
      let number = |value: Option<u64>| value.map_or_else(|| "null".to_owned(), |value| value.to_string());
      format!(
         "{{\"capture\":[{w},{h}],\"max\":{:?},\"limit\":{limit},\"pace\":{},\"wholeCapture\":{},\"budgetOn\":{},\
          \"budget\":{},\"stored\":{}}}",
         self.max,
         number(self.pace.map(u64::from)),
         self.whole_capture,
         self.budget_on,
         number(self.budget()),
         number(self.stored),
      )
   }
}

/// Reads the snapshot's fields through `read8` and `read32` (offsets into the state), each only
/// under the function's own test for it: the captures by their tags (none, and nothing more, when
/// the function would return at once), the limit's payload when its tag is set, the pace when
/// its word is set. The stored budget is read after the call ([`stored`]).
pub fn read(read8: impl Fn(usize) -> u8, read32: impl Fn(usize) -> u32) -> Snapshot {
   let capture = if read8(field::CAPTURE_A_SET) & 1 != 0 {
      [read32(field::CAPTURE_A), read32(field::CAPTURE_A + 4)]
   } else if read8(field::CAPTURE_B_KIND) == 2 {
      return Snapshot::default();
   } else {
      [read32(field::CAPTURE_B), read32(field::CAPTURE_B + 4)]
   };
   let limit = (read8(field::LIMIT_SET) & 1 != 0).then(|| Limit {
      pixels: i32::from_ne_bytes(read32(field::LIMIT_PIXELS).to_ne_bytes()),
      fps:    read32(field::LIMIT_FPS),
      rest:   std::array::from_fn(|i| read32(field::LIMIT_REST + i * 4)),
   });
   Snapshot {
      capture: Some(capture),
      max: std::array::from_fn(|i| read32(field::MAX + i * 4)),
      limit,
      pace: (read32(field::PACE_SET) != 0).then(|| read32(field::PACE)),
      whole_capture: read8(field::WHOLE_CAPTURE),
      budget_on: read8(field::BUDGET_ON),
      stored: None,
   }
}

/// The budget stored after the function, read through `read32` and `read64`: the budget only when
/// its tag (compared as a 32-bit word, as the function does) is 1.
pub fn stored(read32: impl Fn(usize) -> u32, read64: impl Fn(usize) -> u64) -> Option<u64> {
   (read32(field::SPEC_SET) == 1).then(|| read64(field::SPEC_BUDGET))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn snapshot() -> Snapshot {
      Snapshot { capture: Some([1920, 1080]), max: [1280, 720, 30, 0, 0, 0], budget_on: 1, ..Snapshot::default() }
   }

   fn limit(pixels: i32) -> Option<Limit> {
      Some(Limit { pixels, fps: 30, rest: [0; 3] })
   }

   #[test]
   fn the_budget_follows_the_function() {
      assert_eq!(snapshot().budget(), Some(921_600), "the most's size");
      assert_eq!(Snapshot { limit: limit(409_920), ..snapshot() }.budget(), Some(409_920), "a smaller pixel count");
      assert_eq!(Snapshot { limit: limit(2_073_600), ..snapshot() }.budget(), Some(921_600), "a larger count never raises it");
      assert_eq!(Snapshot { limit: limit(-1), ..snapshot() }.budget(), Some(921_600), "no count");
      assert_eq!(Snapshot { max: [0; 6], limit: limit(409_920), ..snapshot() }.budget(), Some(409_920));
      assert_eq!(Snapshot { max: [0; 6], ..snapshot() }.budget(), Some(0));
      let whole = Snapshot { whole_capture: 1, limit: limit(409_920), ..snapshot() };
      assert_eq!(whole.budget(), Some(2_073_600), "the capture's own size");
      assert_eq!(Snapshot { budget_on: 0, ..snapshot() }.budget(), Some(2_073_600));
      let none = Snapshot { capture: None, ..snapshot() };
      assert_eq!(none.budget(), None, "no capture: the function returns before any budget");
      assert_eq!(none.json(), "{\"capture\":null,\"budget\":null}");
   }

   /// The offsets a made-up state was read at.
   type Seen = std::rc::Rc<std::cell::RefCell<Vec<usize>>>;

   /// A made-up state: each field's value is its offset, tags as given.
   fn state(a_set: u8, b_kind: u8, limit_set: u8, pace_set: u32) -> (impl Fn(usize) -> u8, impl Fn(usize) -> u32, Seen) {
      let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
      let (seen8, seen32) = (seen.clone(), seen.clone());
      let read8 = move |at: usize| {
         seen8.borrow_mut().push(at);
         match at {
            field::CAPTURE_A_SET => a_set,
            field::CAPTURE_B_KIND => b_kind,
            field::LIMIT_SET => limit_set,
            _ => (at & 0xff) as u8,
         }
      };
      let read32 = move |at: usize| {
         seen32.borrow_mut().push(at);
         if at == field::PACE_SET { pace_set } else { u32::try_from(at).unwrap() }
      };
      (read8, read32, seen)
   }

   #[test]
   fn reads_only_what_the_function_reads() {
      let (read8, read32, seen) = state(1, 0, 1, 1);
      let all = read(read8, read32);
      assert_eq!(all.capture, Some([0x37ec, 0x37f0]));
      assert_eq!(all.max, [0x3e58, 0x3e5c, 0x3e60, 0x3e64, 0x3e68, 0x3e6c]);
      assert_eq!(all.limit, Some(Limit { pixels: 0x37bc, fps: 0x37c0, rest: [0x37c4, 0x37c8, 0x37cc] }));
      assert_eq!(all.pace, Some(0x37d4));
      assert!(!seen.borrow().contains(&field::CAPTURE_B), "capture B unread while A is set");

      let (read8, read32, seen) = state(0, 0, 0, 0);
      let second = read(read8, read32);
      assert_eq!(second.capture, Some([0x3a8c, 0x3a90]));
      assert_eq!((second.limit, second.pace), (None, None));
      let seen = seen.borrow();
      for unset in [field::CAPTURE_A, field::LIMIT_PIXELS, field::LIMIT_FPS, field::LIMIT_REST, field::PACE] {
         assert!(!seen.contains(&unset), "{unset:#x} read while unset");
      }

      let (read8, read32, seen) = state(0, 2, 1, 1);
      assert_eq!(read(read8, read32), Snapshot::default(), "no capture: nothing more");
      assert_eq!(*seen.borrow(), vec![field::CAPTURE_A_SET, field::CAPTURE_B_KIND]);

      assert_eq!(stored(|_| 1, |at| u64::try_from(at).unwrap()), Some(0x38));
      assert_eq!(stored(|_| 0, |_| panic!("the budget read while none is stored")), None);
      let json = Snapshot { stored: Some(921_600), ..snapshot() }.json();
      assert!(json.starts_with("{\"capture\":[1920,1080],\"max\":[1280, 720, 30, 0, 0, 0],\"limit\":null"), "{json}");
      assert!(json.contains("\"budget\":921600,\"stored\":921600"), "{json}");
   }

   #[test]
   fn the_check_wants_start_budget_and_count() {
      let bytes = |text: &str| scan::pat(text).into_iter().map(|byte| byte.unwrap_or(0)).collect::<Vec<_>>();
      let mut code = bytes(START);
      code.resize(BUDGET_AT, 0x90);
      code.extend(bytes(BUDGET));
      code.extend(bytes(COUNT));
      assert_eq!(check_code(&code), Ok(()));
      let mut twice = code.clone();
      twice.extend(bytes(COUNT));
      assert!(check_code(&twice).is_err(), "the count read twice");
      let mut moved = code.clone();
      moved.insert(BUDGET_AT, 0x90);
      assert!(check_code(&moved).is_err(), "the budget elsewhere");
      let mut other = code;
      other[6] = 3;
      assert!(check_code(&other).is_err(), "another kind");
   }
}
