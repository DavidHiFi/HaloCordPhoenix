//! Go Live above 60 frames a second.
//!
//! Phoenix's share menu stops at 60 fps, and the app hands the engine that rate twice:
//!
//! - in the video settings message, as the Go Live quality `{width, height, framerate, least,
//!   start, most}` behind an option tag; one function (media+0x4684c60 in 2.0.100825) copies it
//!   into the send state, where the encoder's frame rate, its rate setup and the bit rate limits
//!   read it;
//! - in the screen capture's options, which the capture start (media+0x47b32f0) copies before it
//!   offers PipeWire `max(requested, 60)` frames a second.
//!
//! Each hook rewrites a requested 60 to Halo's rate before Discord's own code reads it, on the
//! same thread, in the message or options the caller just made. Other rates (5, 15, 30) are left
//! as picked. Found by code shape: the quality copy (its option test, the 24-byte copy into the
//! state) and the capture's `cmp eax, 61; push 60; pop rcx; cmovae ecx, eax`, each unique, with
//! the offsets read from those instructions, and each function's own prologue before them.

use crate::scan::{
   Library,
   Pat,
   function_of,
   matches,
   pat,
   u32_at,
};

/// The rate Discord's menu tops out at, the one rewritten.
pub const DISCORDS_MOST: u32 = 60;
/// Rates a stream may be raised to.
pub const LEAST_FPS: u32 = 61;
pub const MOST_FPS: u32 = 360;

/// `cmp dword [rbx+tag], 1; jne; mov rax, [rbx+q+0x10]; mov [rsp+..], rax; movups xmm0, [rbx+q];
/// movups [rsp+..], xmm0; mov rax, [rbx+q+0x10]; mov [r15+s+0x10], rax; movups xmm0, [rbx+q];
/// movaps [r15+s], xmm0`: the quality copied from the message (rbx) into the state (r15).
pub const QUALITY_COPY: &str = "83 bb .. .. .. .. 01 0f 85 .. .. .. .. 48 8b 83 .. .. .. .. 48 89 44 24 .. \
                                0f 10 83 .. .. .. .. 0f 11 44 24 .. 48 8b 83 .. .. .. .. 49 89 87 .. .. .. .. \
                                0f 10 83 .. .. .. .. 41 0f 29 87 .. .. .. ..";
/// The handler's prologue: pushes, a large frame, r8d/rcx/rdx kept, the message in rbx (`mov
/// rbx, rsi`), the state in r15 (`mov r15, rdi`).
pub const HANDLER_START: &str = "55 41 57 41 56 41 55 41 54 53 48 81 ec .. .. .. .. 44 89 44 24 .. 48 89 4c 24 .. \
                                 48 89 94 24 .. .. .. .. 48 89 f3 49 89 ff";
/// `mov eax, [rsp+X]; cmp eax, 61; push 60; pop rcx; cmovae ecx, eax`: the capture's offer.
pub const OFFER: &str = "8b 84 24 .. .. .. .. 83 f8 3d 6a 3c 59 0f 43 c8";
/// `push count; pop rcx; lea rdi, [rsp+Y]; mov rsi, r15; rep movsb`: the options copied.
pub const OPTIONS_COPY: &str = "6a .. 59 48 8d bc 24 .. .. .. .. 4c 89 fe f3 a4";
/// The capture start's prologue: pushes and its first stack probe page.
pub const CAPTURE_START: &str = "55 41 57 41 56 41 55 41 54 53 48 81 ec 00 10 00 00 48 c7 04 24 00 00 00 00";
/// `mov r14d, [rsi+X]; cmp r14d, 1; adc r14d, 0`: the encoder's frame rate, `max(rate, 1)`, read
/// from the send state; X must be the copied quality's third word, which proves that word is the
/// frame rate.
const RATE_USE: &str = "44 8b b6 .. .. .. .. 41 83 fe 01 41 83 d6 00";
/// `mov r15, rdx`: the options in r15.
const OPTIONS_IN_R15: &str = "49 89 d7";

/// How far before a landmark its function may start.
const HANDLER_WITHIN: usize = 0x400;
const CAPTURE_WITHIN: usize = 0x2000;

/// What the file says about the two hooks, addresses relative to the library's load address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rates {
   /// The video settings handler, and where its message keeps the quality's option tag and frame
   /// rate.
   pub handler:          u64,
   pub tag_offset:       u32,
   pub framerate_offset: u32,
   /// The capture start, and where its options keep the requested frame rate.
   pub capture:          u64,
   pub requested_offset: u32,
}

fn last_before(code: &[u8], end: usize, shape: &[Pat]) -> Option<usize> {
   (0..end).rev().find(|&at| matches(&code[at..], shape))
}

/// In the quality copy: the option tag's and the frame rate's offsets in the message, and the frame
/// rate's in the send state.
///
/// # Errors
///
/// When the copy doesn't read consistently.
pub fn read_quality_copy(copy: &[u8]) -> Result<(u32, u32, u32), &'static str> {
   if !matches(copy, &pat(QUALITY_COPY)) {
      return Err("the quality copy is not there");
   }
   let at = |offset| u32_at(copy, offset).ok_or("short code");
   let (tag, tail, quality) = (at(2)?, at(16)?, at(28)?);
   let (tail2, state_tail, quality2, state) = (at(40)?, at(47)?, at(54)?, at(62)?);
   if tail != quality + 0x10 || tail2 != tail || quality2 != quality || state_tail != state + 0x10 {
      return Err("the quality copy doesn't copy one 24-byte quality");
   }
   if tag >= quality || quality > 0x1000 {
      return Err("the quality's place in the message is not sane");
   }
   Ok((tag, quality + 8, state + 8))
}

/// In `code` (the capture's start up to past its offer): the requested rate's offset in the
/// options, from the copy into the frame and the offer's read of it.
///
/// # Errors
///
/// When the copy or the offer don't read consistently.
pub fn read_offer(code: &[u8], offer: usize) -> Result<u32, &'static str> {
   if !matches(code, &pat(CAPTURE_START)) {
      return Err("the capture start is not there");
   }
   let head = &code[..code.len().min(0x80)];
   if !(0..head.len()).any(|at| matches(&head[at..], &pat(OPTIONS_IN_R15))) {
      return Err("the capture start doesn't keep its options in r15");
   }
   let copies = (0..offer).filter(|&at| matches(&code[at..], &pat(OPTIONS_COPY))).collect::<Vec<_>>();
   let [copy] = copies[..] else {
      return Err("the options are not copied once");
   };
   let count = u32::from(*code.get(copy + 1).ok_or("short code")?);
   let into = u32_at(code, copy + 7).ok_or("short code")?;
   let read = u32_at(code, offer + 3).ok_or("short code")?;
   let offset = read.checked_sub(into).ok_or("the offer doesn't read the copied options")?;
   if offset.checked_add(4).is_none_or(|end| end > count) {
      return Err("the offer doesn't read the copied options");
   }
   Ok(offset)
}

/// Finds both hooks in the library file.
///
/// # Errors
///
/// When a landmark is missing, not unique, or doesn't read consistently.
pub fn find_in_file(library: &Library) -> Result<Rates, String> {
   let copies = library.find(&pat(QUALITY_COPY))?;
   let [copy] = copies.as_slice() else {
      return Err(format!("the quality copy was found {} times (one wanted)", copies.len()));
   };
   let lead = (*copy).min(HANDLER_WITHIN as u64);
   let code = library.read(copy - lead, usize::try_from(lead).unwrap_or(0) + pat(QUALITY_COPY).len())?;
   let lead = usize::try_from(lead).unwrap_or(0);
   let start = last_before(&code, lead, &pat(HANDLER_START)).ok_or("the settings handler's start is not where expected")?;
   let (tag_offset, framerate_offset, state_rate) = read_quality_copy(&code[lead..])?;
   let handler = library.addr_of(copy - lead as u64 + start as u64).ok_or("the handler is outside the code")?;
   let starts = library.function_starts()?;
   let copy_addr = library.addr_of(*copy).ok_or("the copy is outside the code")?;
   if function_of(&starts, copy_addr) != Some(handler) {
      return Err("the quality copy is not in the function starting there".to_owned());
   }
   let uses = library.find(&pat(RATE_USE))?;
   let mut rate_reads = Vec::new();
   for hit in uses {
      rate_reads.push(u32_at(&library.read(hit + 3, 4)?, 0).unwrap_or(0));
   }
   if !rate_reads.contains(&state_rate) {
      return Err("the copied quality's third word is not what the encoder reads as its frame rate".to_owned());
   }

   let offers = library.find(&pat(OFFER))?;
   let [offer] = offers.as_slice() else {
      return Err(format!("the capture's frame rate offer was found {} times (one wanted)", offers.len()));
   };
   let lead = (*offer).min(CAPTURE_WITHIN as u64);
   let code = library.read(offer - lead, usize::try_from(lead).unwrap_or(0) + pat(OFFER).len())?;
   let lead = usize::try_from(lead).unwrap_or(0);
   let start = last_before(&code, lead, &pat(CAPTURE_START)).ok_or("the capture start is not where expected")?;
   let requested_offset = read_offer(&code[start..], lead - start)?;
   let capture = library.addr_of(offer - lead as u64 + start as u64).ok_or("the capture start is outside the code")?;
   let offer_addr = library.addr_of(*offer).ok_or("the offer is outside the code")?;
   if function_of(&starts, offer_addr) != Some(capture) {
      return Err("the offer is not in the function starting there".to_owned());
   }
   Ok(Rates { handler, tag_offset, framerate_offset, capture, requested_offset })
}

/// The rate to write in place of `requested`, or None to leave it: only Discord's top rate, and
/// only while a rate above it is set.
#[must_use]
pub const fn raised(requested: u32, want: u32) -> Option<u32> {
   if want >= LEAST_FPS && want <= MOST_FPS && requested == DISCORDS_MOST { Some(want) } else { None }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn bytes(shape: &str, fill: u8) -> Vec<u8> {
      pat(shape).into_iter().map(|byte| byte.unwrap_or(fill)).collect()
   }

   /// The quality copy as 2.0.100825 has it: tag 0xe0, quality 0xe4, state 0x4790.
   fn copy() -> Vec<u8> {
      let mut code = bytes(QUALITY_COPY, 0);
      for (at, value) in [(2, 0xe0_u32), (16, 0xf4), (28, 0xe4), (40, 0xf4), (47, 0x47a0), (54, 0xe4), (62, 0x4790)] {
         code[at..at + 4].copy_from_slice(&value.to_le_bytes());
      }
      code
   }

   #[test]
   fn the_quality_copy_reads() {
      assert_eq!(read_quality_copy(&copy()), Ok((0xe0, 0xec, 0x4798)));
      let mut wrong = copy();
      wrong[54..58].copy_from_slice(&0xe8_u32.to_le_bytes());
      assert!(read_quality_copy(&wrong).is_err(), "two different qualities");
      let mut wrong = copy();
      wrong[47..51].copy_from_slice(&0x4798_u32.to_le_bytes());
      assert!(read_quality_copy(&wrong).is_err(), "not one 24-byte copy");
   }

   /// A capture start: prologue, `mov r15, rdx`, the options copy (0x6c bytes to rsp+0xb8) and
   /// the offer reading rsp+0x120.
   fn capture(into: u32, read: u32, count: u8) -> (Vec<u8>, usize) {
      let mut code = bytes(CAPTURE_START, 0);
      code.extend(bytes("48 81 ec 78 0d 00 00 49 89 d7", 0));
      code.extend([0x90; 16]);
      let mut copy = bytes(OPTIONS_COPY, 0);
      copy[1] = count;
      copy[7..11].copy_from_slice(&into.to_le_bytes());
      code.extend(copy);
      code.extend([0x90; 32]);
      let offer = code.len();
      let mut shape = bytes(OFFER, 0);
      shape[3..7].copy_from_slice(&read.to_le_bytes());
      code.extend(shape);
      (code, offer)
   }

   #[test]
   fn the_requested_rate_is_found() {
      let (code, offer) = capture(0xb8, 0x120, 0x6c);
      assert_eq!(read_offer(&code, offer), Ok(0x68));
      let (code, offer) = capture(0xb8, 0x128, 0x6c);
      assert!(read_offer(&code, offer).is_err(), "past the copied options");
      let (code, offer) = capture(0x130, 0x120, 0x6c);
      assert!(read_offer(&code, offer).is_err(), "before the copied options");
   }

   #[test]
   fn only_discords_top_rate_is_raised() {
      assert_eq!(raised(60, 144), Some(144));
      assert_eq!(raised(30, 144), None);
      assert_eq!(raised(60, 0), None);
      assert_eq!(raised(60, 60), None);
      assert_eq!(raised(60, 1000), None);
      assert_eq!(raised(144, 144), None);
   }
}
